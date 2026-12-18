use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use sb_core::{CreateNoteInput, Vault};
use sb_server::{AppState, bind_server};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "sb_server", about = "Second Brain local web server")]
struct Cli {
    /// Path to the local Second Brain vault directory.
    #[arg(long, default_value = "./vault")]
    vault: PathBuf,

    /// Address to bind the local HTTP server to.
    #[arg(long, default_value = "127.0.0.1:3030")]
    bind: SocketAddr,

    /// Open the UI automatically in the system browser on startup.
    #[arg(long, default_value_t = false)]
    open: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let is_fresh_vault = !cli.vault.join(".second-brain").join("index.db").exists();
    let vault = Vault::open(&cli.vault)?;

    if is_fresh_vault && vault.overview()?.note_count == 0 {
        seed_welcome_note(&vault)?;
    }

    let state = AppState::new(vault);
    let (addr, server_fut) = bind_server(state, cli.bind).await?;
    let url = format!("http://{addr}");
    tracing::info!("Second Brain running at {url} (vault: {})", cli.vault.display());

    if cli.open {
        let _ = open::that(&url);
    }

    server_fut.await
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
- **Web, Video & Schedule Links**: Paste a URL or write `@[embed](https://www.youtube.com/watch?v=dQw4w9WgXcQ)`. Remote content is never saved locally unless you explicitly click **Save Snapshot**.
"#
        .to_string(),
        ..Default::default()
    })?;
    Ok(())
}
