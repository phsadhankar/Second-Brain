use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Complete note representation loaded from disk and indexed in SQLite.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Note {
    pub id: Uuid,
    pub title: String,
    /// Normalized relative folder path (`""` for vault root, `"projects/rust"` for nested folders).
    pub folder_path: String,
    /// File name stem without `.md`.
    pub slug: String,
    /// Relative path within vault, e.g. `"projects/rust/overview.md"`.
    pub relative_path: String,
    /// Explicit tags stored in YAML frontmatter.
    pub tags: Vec<String>,
    /// Inline `#tags` extracted from Markdown body.
    pub inline_tags: Vec<String>,
    /// Whether the note is pinned to the top of note listings.
    #[serde(default)]
    pub pinned: bool,
    /// Markdown body (without YAML frontmatter).
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// SHA-256 content hash for future sync conflict detection.
    pub content_hash: String,
    /// Monotonic local revision number for sync extensibility.
    pub revision: i64,
}

impl Note {
    /// Returns deduplicated sorted union of frontmatter tags and inline `#tags`.
    pub fn all_tags(&self) -> Vec<String> {
        let mut set = std::collections::BTreeSet::new();
        for t in &self.tags {
            let norm = normalize_tag(t);
            if !norm.is_empty() {
                set.insert(norm);
            }
        }
        for t in &self.inline_tags {
            let norm = normalize_tag(t);
            if !norm.is_empty() {
                set.insert(norm);
            }
        }
        set.into_iter().collect()
    }

    /// Computes a deterministic SHA-256 hash of canonical note fields.
    pub fn compute_content_hash(
        title: &str,
        folder_path: &str,
        tags: &[String],
        body: &str,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(title.as_bytes());
        hasher.update(b"\n");
        hasher.update(folder_path.as_bytes());
        hasher.update(b"\n");
        for tag in tags {
            hasher.update(tag.as_bytes());
            hasher.update(b",");
        }
        hasher.update(b"\n");
        hasher.update(body.as_bytes());
        format!("{:x}", hasher.finalize())
    }
}

/// Normalizes a tag by trimming leading `#`, whitespace, and lowercasing.
pub fn normalize_tag(raw: &str) -> String {
    raw.trim().trim_start_matches('#').to_lowercase()
}

/// Lightweight note summary for sidebars, folder listings, and navigation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NoteSummary {
    pub id: Uuid,
    pub title: String,
    pub folder_path: String,
    pub slug: String,
    pub relative_path: String,
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    pub updated_at: DateTime<Utc>,
    pub revision: i64,
}

/// Hierarchical folder tree node.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderNode {
    pub name: String,
    pub path: String,
    pub note_count: usize,
    pub children: Vec<FolderNode>,
}

/// Tag usage count across the vault.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TagCount {
    pub tag: String,
    pub count: usize,
}

/// Kind of internal note-to-note link.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    WikiLink,
    MarkdownNoteLink,
}

/// Outgoing link parsed from a note's Markdown body.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinkRef {
    pub raw_target: String,
    pub alias: Option<String>,
    pub kind: LinkKind,
    pub resolved_note_id: Option<Uuid>,
    pub resolved_title: Option<String>,
    pub resolved_path: Option<String>,
}

/// Incoming backlink pointing to the current note.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BacklinkInfo {
    pub source_id: Uuid,
    pub source_title: String,
    pub source_path: String,
    pub source_folder: String,
    pub raw_target: String,
    pub snippet: String,
}

/// Classification of embedded or linked remote media/pages.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EmbedKind {
    YouTube,
    Vimeo,
    DirectVideo,
    ScheduleOrCalendar,
    WebPage,
}

/// Structured preview descriptor for an embed or remote link inside a note.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmbedDescriptor {
    pub url: String,
    pub kind: EmbedKind,
    pub provider: String,
    pub title: Option<String>,
    /// Safe iframe/video URL when embeddable (e.g. youtube-nocookie, player.vimeo.com, or mp4).
    pub embed_url: Option<String>,
    pub is_explicit_embed: bool,
}

/// Query parameters for searching notes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchQuery {
    pub query: String,
    pub folder: Option<String>,
    pub tag: Option<String>,
    pub limit: usize,
}

/// Ranked full-text search hit across title, body, tags, and folder path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub id: Uuid,
    pub title: String,
    pub folder_path: String,
    pub relative_path: String,
    pub tags: Vec<String>,
    pub snippet: String,
    pub rank: f64,
    pub updated_at: DateTime<Utc>,
}

/// Input payload for creating a new note.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CreateNoteInput {
    pub title: String,
    #[serde(default)]
    pub folder_path: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub body: String,
}

/// Input payload for updating an existing note.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct UpdateNoteInput {
    pub title: Option<String>,
    pub tags: Option<Vec<String>>,
    pub pinned: Option<bool>,
    pub body: Option<String>,
}

/// Input payload for moving (and optionally renaming slug of) a note.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MoveNoteInput {
    pub target_folder: String,
    pub new_slug: Option<String>,
}

/// Full note view returned to UI/API callers, including links, backlinks, embeds, and sanitized HTML.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteDetail {
    pub note: Note,
    pub all_tags: Vec<String>,
    pub html_preview: String,
    pub outgoing_links: Vec<LinkRef>,
    pub backlinks: Vec<BacklinkInfo>,
    pub embeds: Vec<EmbedDescriptor>,
}

/// Tombstone record for deleted notes (sync-extensible).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tombstone {
    pub note_id: Uuid,
    pub deleted_at: DateTime<Utc>,
    pub last_path: String,
}

/// Complete overview of a vault's structure and metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultOverview {
    pub vault_path: String,
    pub note_count: usize,
    pub folders: FolderNode,
    pub notes: Vec<NoteSummary>,
    pub tags: Vec<TagCount>,
}

/// Saved offline HTML snapshot metadata (opt-in only).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotEntry {
    pub filename: String,
    pub created_at: DateTime<Utc>,
    pub size_bytes: u64,
}

/// Rendered preview response for unsaved Markdown drafts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftRenderResult {
    pub html_preview: String,
    pub outgoing_links: Vec<LinkRef>,
    pub embeds: Vec<EmbedDescriptor>,
}

/// Node in the vault knowledge graph.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphNode {
    pub id: Uuid,
    pub title: String,
    pub folder_path: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub backlink_count: usize,
    pub outgoing_count: usize,
}

/// Directed link edge in the vault knowledge graph.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphEdge {
    pub source: Uuid,
    pub target: Uuid,
}

/// Knowledge graph payload for visual and accessible adjacency exploration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnowledgeGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

/// Starter template metadata discovered under `templates/`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TemplateInfo {
    pub id: Uuid,
    pub title: String,
    pub relative_path: String,
    pub tags: Vec<String>,
}

/// Input payload for creating a note from a template.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CreateFromTemplateInput {
    pub template_id: Uuid,
    pub title: String,
    #[serde(default)]
    pub folder_path: String,
}

/// Input payload for opening/creating today's Daily Note.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct DailyNoteInput {
    /// Optional `YYYY-MM-DD` override; defaults to today's UTC/local date.
    pub date: Option<String>,
}

/// Input payload for quick-capturing a timestamped entry.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct QuickCaptureInput {
    pub text: String,
    /// Optional target (`"daily"` or `"inbox"`); defaults to `"daily"`.
    #[serde(default)]
    pub target: Option<String>,
}
