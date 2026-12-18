# Second Brain

A local-first Rust workspace for capturing, organizing, searching, and connecting Markdown notes, nested folders, tags, backlinks, and web/video references.

See [ARCHITECTURE.md](ARCHITECTURE.md) for the MVP architecture, stack tradeoffs, sync-extensibility design, and assumptions.

## Features
- **Obsidian-Style Live Preview**: Default **Live** editing mode renders formatted Markdown everywhere except the cursor's active line/block (revealing raw Markdown inline), alongside `Source`, `Split`, and `Reading` views.
- **Markdown Notes & Pinning**: Create, edit, pin, preview, and delete notes saved as plain `.md` files with YAML frontmatter (`id`, `title`, `tags`, `pinned`, `created_at`, `updated_at`).
- **Nested Folders & Tags**: Organize notes in nested directories, rename/move folders and move notes without breaking backlinks, and autocomplete `[[Wiki Links]]` and `#tags`.
- **Daily Notes, Templates & Quick Capture**: Open today's Daily Note (`daily/YYYY-MM-DD.md`), instantiate notes from `templates/` (`{{title}}`, `{{date}}`), and append timestamped thoughts via Quick Capture.
- **Knowledge Graph & Backlinks**: Bidirectional `[[Wiki Links]]` and relative `.md` links with backlink snippets, plus an interactive SVG Knowledge Graph paired with an accessible adjacency list.
- **Fast Search**: SQLite FTS5 full-text and prefix search across note contents, titles, tags, and folder names.
- **Web, Video & Schedule Embeds**: Detects YouTube, Vimeo, direct `.mp4`/`.webm` videos, schedule/calendar links, and general web pages. Probes remote pages on demand in memory (respecting `X-Frame-Options` and `Content-Security-Policy`) without caching remote content locally unless you explicitly save an offline snapshot (viewable/deletable in the Snapshots manager).
- **In-App & System Browser Opening**: Opens embeddable content inside the app (and opens arbitrary remote pages in a native in-app WebView window in `sb_desktop`), with a reliable **System Browser** action everywhere.
- **Open Import & Export**: Export and import portable `.zip` vaults containing plain `.md` files, folders, and `manifest.json`.
- **Accessibility**: Semantic HTML5 landmarks, skip-to-editor link, ARIA tree/listbox/live regions, visible focus rings, light/dark themes, and keyboard shortcuts.

## Workspace Layout
- `crates/sb_core` — Pure Rust storage, frontmatter, Markdown/wiki-link/embed parser, SQLite FTS5 index, open export/import, and safe on-demand remote probe.
- `crates/sb_server` — `axum` REST API and self-contained accessible Web UI.
- `crates/sb_desktop` — Native desktop shell (`tao` + `wry`) hosting the local app and opening remote web pages in secondary in-app WebView windows.

## Prerequisites
- **Rust toolchain** (edition 2024, `rustc >= 1.88`)
- **SQLite3** development library (`sqlite3`, or build with `--features sb_core/bundled-sqlite`)
- **Linux desktop (`sb_desktop`)**: GTK 3, WebKitGTK 4.1, and libsoup 3 development packages:
  - Arch / Garuda: `sudo pacman -S gtk3 webkit2gtk-4.1 libsoup3 sqlite`
  - Ubuntu / Debian: `sudo apt install libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev libsqlite3-dev`
  - Fedora: `sudo dnf install gtk3-devel webkit2gtk4.1-devel libsoup3-devel sqlite-devel`

> Note: `sb_server` does not require GTK or WebKitGTK and can run headlessly or in any web browser.

## Setup & Running

### Option 1: Native Desktop App (`sb_desktop`)
```bash
cargo run -p sb_desktop -- --vault ./my-vault
```

### Option 2: Local Web Server (`sb_server`)
```bash
cargo run -p sb_server -- --vault ./my-vault --bind 127.0.0.1:3030 --open
```
Then open `http://127.0.0.1:3030` in your browser.

## Keyboard Shortcuts
- `Ctrl+K` — Focus search bar
- `Ctrl+N` — Create new note
- `Ctrl+Shift+D` — Open today's Daily Note
- `Ctrl+Shift+C` — Open Quick Capture
- `Ctrl+S` — Save current note immediately
- `Ctrl+E` — Cycle view mode (`Live` / `Source` / `Split` / `Reading`)
- `Alt+M` — Move current note to another folder

## Testing
```bash
# Run all unit and HTTP integration tests
cargo test --workspace

# Lint with clippy
cargo clippy --workspace --all-targets
```
