use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use sb_core::{CreateNoteInput, Vault};
use sb_server::{AppState, bind_server};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tao::window::{Window, WindowBuilder, WindowId};
use tracing_subscriber::EnvFilter;
use url::Url;
use wry::{WebView, WebViewBuilder};

#[derive(Debug, Parser)]
#[command(name = "sb_desktop", about = "Second Brain native desktop application")]
struct Cli {
    /// Path to the local Second Brain vault directory (overrides saved last vault).
    #[arg(long)]
    vault: Option<PathBuf>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize, Default)]
struct DesktopConfig {
    last_vault: Option<PathBuf>,
}

fn config_file_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return Some(PathBuf::from(xdg).join("second-brain").join("config.json"));
    }
    std::env::var("HOME")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .map(|h| PathBuf::from(h).join(".config").join("second-brain").join("config.json"))
}

fn resolve_and_persist_vault_path(cli_vault: Option<PathBuf>) -> PathBuf {
    let cfg_path = config_file_path();
    let mut cfg = cfg_path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<DesktopConfig>(&raw).ok())
        .unwrap_or_default();

    let chosen = cli_vault
        .or_else(|| cfg.last_vault.clone())
        .unwrap_or_else(|| PathBuf::from("./vault"));

    cfg.last_vault = Some(chosen.clone());
    if let Some(p) = cfg_path {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&cfg) {
            let _ = std::fs::write(p, json);
        }
    }
    chosen
}

#[derive(Debug)]
enum UserEvent {
    OpenRemoteWindow(String),
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let vault_path = resolve_and_persist_vault_path(cli.vault);
    let is_fresh_vault = !vault_path.join(".second-brain").join("index.db").exists();
    let vault = Vault::open(&vault_path)?;

    if is_fresh_vault && vault.overview()?.note_count == 0 {
        seed_welcome_note(&vault)?;
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let (addr_tx, addr_rx) = std::sync::mpsc::channel::<Result<SocketAddr>>();
    let server_vault = vault.clone();
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Runtime::new() {
            Ok(rt) => rt,
            Err(e) => {
                let _ = addr_tx.send(Err(e.into()));
                return;
            }
        };
        rt.block_on(async move {
            let state = AppState::new(server_vault).with_in_app_handler(Arc::new(move |url| {
                proxy
                    .send_event(UserEvent::OpenRemoteWindow(url.to_string()))
                    .map_err(|e| anyhow::anyhow!("Desktop event loop unavailable: {e}"))?;
                Ok(())
            }));
            let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
            match bind_server(state, bind_addr).await {
                Ok((addr, fut)) => {
                    let _ = addr_tx.send(Ok(addr));
                    if let Err(err) = fut.await {
                        tracing::error!("Embedded server error: {err}");
                    }
                }
                Err(err) => {
                    let _ = addr_tx.send(Err(err));
                }
            }
        });
    });

    let bound_addr = addr_rx
        .recv()
        .map_err(|e| anyhow::anyhow!("Failed to receive embedded server address: {e}"))??;
    let app_url = format!("http://{bound_addr}");
    tracing::info!(
        "Second Brain Desktop starting on {app_url} (vault: {})",
        vault_path.display()
    );

    let mut windows: HashMap<WindowId, (Window, WebView)> = HashMap::new();
    let (main_win, main_wv) =
        create_webview_window("Second Brain", &app_url, (1360.0, 860.0), &event_loop)?;
    let main_window_id = main_win.id();
    windows.insert(main_window_id, (main_win, main_wv));

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                window_id,
                ..
            } => {
                windows.remove(&window_id);
                if window_id == main_window_id || windows.is_empty() {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::OpenRemoteWindow(url)) => {
                if let Ok(parsed) = Url::parse(&url)
                    && (parsed.scheme() == "http" || parsed.scheme() == "https")
                {
                    let title = format!(
                        "Remote View — {}",
                        parsed.host_str().unwrap_or("Web Page")
                    );
                    match create_webview_window(&title, parsed.as_str(), (1120.0, 760.0), target) {
                        Ok((win, wv)) => {
                            windows.insert(win.id(), (win, wv));
                        }
                        Err(err) => {
                            tracing::warn!(
                                "In-app WebView window failed ({err}); falling back to system browser"
                            );
                            let _ = open::that(parsed.as_str());
                        }
                    }
                }
            }
            _ => {}
        }
    });
}

fn create_webview_window(
    title: &str,
    url: &str,
    size: (f64, f64),
    event_loop: &EventLoopWindowTarget<UserEvent>,
) -> Result<(Window, WebView)> {
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(size.0, size.1))
        .build(event_loop)?;

    let builder = WebViewBuilder::new()
        .with_url(url)
        .with_new_window_req_handler(|req_url| {
            if let Ok(parsed) = Url::parse(&req_url)
                && (parsed.scheme() == "http" || parsed.scheme() == "https")
            {
                let _ = open::that(parsed.as_str());
            }
            false
        });

    #[cfg(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    ))]
    let webview = builder.build(&window)?;

    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    )))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window
            .default_vbox()
            .ok_or_else(|| anyhow::anyhow!("GTK window missing default vbox"))?;
        builder.build_gtk(vbox)?
    };

    Ok((window, webview))
}

fn seed_welcome_note(vault: &Vault) -> Result<()> {
    vault.create_note(CreateNoteInput {
        title: "Welcome to Second Brain".to_string(),
        folder_path: String::new(),
        tags: vec!["getting-started".to_string()],
        body: r#"# Welcome to Second Brain

Your notes are stored locally as plain Markdown files with YAML frontmatter.

## Quick Tips
- **Live Preview**: Inactive lines render formatted Markdown while your cursor's active line reveals raw Markdown syntax.
- **Nested Folders**: Create folders like `projects/rust` and move notes between them at any time.
- **Tags**: Add tags in the header or inline like `#ideas` and `#work/planning`.
- **Backlinks & Autocomplete**: Type `[[` to link notes or `#` to autocomplete tags.
- **Daily Notes & Quick Capture**: Press `Ctrl+Shift+D` for today's Daily Note or `Ctrl+Shift+C` to capture a quick thought.
- **Search**: Press `Ctrl+K` to search across contents, titles, tags, and folder names.
- **Web, Video & Schedule Links**: Paste a URL or write `@[embed](https://www.youtube.com/watch?v=dQw4w9WgXcQ)`. Click **Open in App** to view remote pages (including schedule/calendar pages) inside an in-app window, or **System Browser** to open externally.
"#
        .to_string(),
        ..Default::default()
    })?;
    Ok(())
}
