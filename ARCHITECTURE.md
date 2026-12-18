# Second Brain — MVP Architecture & Design Notes

## 1. Goals & Scope
Second Brain is a local-first knowledge workspace for capturing, organizing, searching, and connecting Markdown notes, nested folders, tags, bidirectional links, and external web/video references.

### Core MVP Requirements
- **Markdown Notes**: Create, edit, preview, and delete notes with YAML frontmatter and sanitized HTML preview.
- **Organization**: Nested folders (backed by real filesystem directories) and hierarchical/flat tags (`#tag`, `#project/subtag`), plus moving notes across folders without breaking identity.
- **Connections & Backlinks**: Support `[[Wiki Links]]` (by title, relative path, or note ID) and standard Markdown relative note links, automatically maintaining an indexed backlink graph.
- **Fast Search**: Full-text search across note contents, titles, tags, and folder paths using SQLite FTS5 with BM25 ranking and match snippets.
- **Web & Video Embeds**: Detect and render structured preview cards for web pages, videos (YouTube, Vimeo, direct `.mp4`/`.webm`), and schedule/calendar links, with an explicit link to open the original URL.
- **In-App & System Browser Viewing**: Open embeddable remote pages inside the app when permitted (`<iframe>` in web mode, or native top-level WebView window in `sb_desktop`), and always offer a reliable **Open in System Browser** action. Do not assume a specific calendar provider or add calendar syncing.
- **Local-First & Sync-Extensible**: Canonical storage is plain Markdown files + YAML frontmatter on disk; derived state (search & backlink index, tombstones/sync metadata) lives in `.second-brain/index.db`. Open ZIP/directory import and export preserves all folders, Markdown notes, and a portable `manifest.json`.
- **No Unsolicited Remote Caching**: Remote pages and videos are never persisted locally unless the user explicitly invokes an opt-in snapshot action.

---

## 2. Rust Stack & Tradeoffs

| Layer | Choice | Why | Tradeoffs |
|---|---|---|---|
| **Core Library (`sb_core`)** | Pure Rust (`pulldown-cmark`, `ammonia`, `serde_yaml_ng`, `rusqlite`, `reqwest`, `zip`) | Decouples domain rules, parsing, storage, and FTS5 search from any UI; fast, deterministic unit/integration testing without a display server. | Requires keeping `sb_core` async-boundary clean (`remote.rs` async, storage/index sync). |
| **Canonical Storage** | Plain `.md` files with YAML frontmatter in nested directories | Human-readable, tool-agnostic, zero lock-in, easy to back up or version with Git. | Moving/renaming files externally requires re-indexing on startup or manual reindex (handled automatically on vault open). |
| **Search & Graph Index** | SQLite + FTS5 (`rusqlite`) in `.second-brain/index.db` | Sub-millisecond full-text + prefix search across content, title, tags, and folder paths; transactional backlink updates; rebuildable from disk at any time. | Derived index can drift if files are modified outside the app while running (mitigated by `reindex()` and content-hash checks). |
| **Local Server & UI (`sb_server`)** | `axum` + semantic HTML5/CSS/JS (zero external JS/CDN dependencies) | Semantic DOM + ARIA landmarks/live regions give strong screen-reader and keyboard accessibility; HTTP API enables headless integration tests and browser usage. | Browser `<iframe>` cannot load remote sites that send `X-Frame-Options: DENY` or `CSP frame-ancestors`; mitigated by probing headers and falling back cleanly. |
| **Native Desktop Shell (`sb_desktop`)** | `tao` + `wry` (`webkit2gtk-4.1` on Linux) | Embeds the local UI in a native window and can open arbitrary remote pages (including restricted calendar/schedule pages) in an in-app secondary WebView window while retaining system browser fallback via `open`. | Requires platform WebView libraries at compile/runtime (`webkit2gtk-4.1` + `gtk+-3.0` on Linux). Keeping `sb_server` independent ensures headless/browser usage always works. |

### Why not pure `egui` or `iced`?
Pure Rust immediate/retained GUI frameworks (`egui`, `iced`) compile without WebKitGTK, **but** they do not include an embedded web engine or video renderer—making in-app remote web pages, video embeds, and full ARIA screen-reader accessibility significantly harder to implement reliably in an MVP. Pairing `sb_core` + `sb_server` + `wry` (`sb_desktop`) gives both pure-Rust core reliability and real WebView rendering.

---

## 3. Modular Project Structure

```text
Second Brain/
├── Cargo.toml                  # Workspace definition & shared dependency versions
├── ARCHITECTURE.md             # MVP architecture, tradeoffs, assumptions
├── README.md                   # Setup, usage, keyboard shortcuts, testing guide
└── crates/
    ├── sb_core/                # Domain, storage, FTS5 search, backlinks, embeds, export/import, remote probe
    │   └── src/
    │       ├── error.rs        # Typed errors (storage, index, validation, remote)
    │       ├── model.rs        # Note, NoteSummary, FolderNode, SearchHit, BacklinkInfo, SyncMetadata
    │       ├── frontmatter.rs  # YAML frontmatter parse & deterministic serialization
    │       ├── markdown.rs     # Wiki-links, tags, headings, sanitized HTML rendering
    │       ├── embeds.rs       # Video/web/calendar URL classification & embed descriptor generation
    │       ├── storage.rs      # Filesystem vault CRUD, nested folders, safe note moves, path traversal guard
    │       ├── index.rs        # SQLite schema, FTS5 search, backlink graph, sync tombstone/revision tracking
    │       ├── export.rs       # Open Markdown+manifest directory & ZIP export/import
    │       └── remote.rs       # Safe on-demand HTTP probe (SSRF/scheme checks, framing headers, OG metadata, opt-in snapshot)
    ├── sb_server/              # Axum REST API + self-contained accessible Web UI
    │   └── src/
    │       ├── api.rs          # JSON endpoints + static UI assets + integration tests
    │       ├── main.rs         # CLI entrypoint (`--vault`, `--bind`, `--open`)
    │       └── assets/         # index.html, style.css, app.js (ARIA landmarks, keyboard shortcuts)
    └── sb_desktop/             # Native desktop WebView app (`tao` + `wry`) wrapping `sb_server`
        └── src/main.rs         # Hosts local UI + opens in-app secondary WebViews or system browser
```

---

## 4. Data & Sync-Extensibility Model

### Note File Format (`.md`)
```markdown
---
id: 6d9b3b2c-1c7e-4b78-8e52-91b5c0c3c401
title: Weekly Planning
tags:
  - planning
  - work/schedule
created_at: 2026-12-17T20:00:00Z
updated_at: 2026-12-17T20:15:00Z
---
# Weekly Planning

Check [[Project Roadmap]] and review the team schedule:
https://calendar.example.com/team
```

### Sync Extensibility (Without Premature Sync Implementation)
- Every note has a stable UUID (`id`) independent of its folder path, so moving a note between folders preserves identity and backlinks.
- `index.db` stores `content_hash` (SHA-256), `updated_at`, `revision` counter, and a `tombstones` table recording deleted note IDs and deletion timestamps—the exact primitives needed for a future LWW/CRDT or Git/WebDAV/S3 sync adapter without changing the note format.

---

## 5. Assumptions & Non-Goals for MVP
1. **Single-user local vault**: Concurrency assumes one active user per vault directory (protected internally by Rust `Mutex`/SQLite transactions).
2. **No calendar syncing or provider lock-in**: Calendar/schedule URLs are treated as generic web links with helpful preview/in-app-open actions; no OAuth, CalDAV, or ICS sync is added unless requested.
3. **No automatic remote caching**: Remote titles/metadata are probed on demand in memory only. Saving a local HTML/text snapshot requires an explicit user action.
4. **No live collaborative editing / CRDT text merge**: Sync hooks (`id`, `revision`, `content_hash`, `tombstones`) are prepared in storage/index for future sync, not implemented as a network protocol in MVP.
5. **Plaintext local storage**: Vault encryption at rest is out of scope for MVP (standard OS disk encryption is assumed).
