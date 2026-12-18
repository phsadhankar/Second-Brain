//! Core library for the Second Brain local-first knowledge application.

pub mod embeds;
pub mod error;
pub mod export;
pub mod frontmatter;
pub mod index;
pub mod markdown;
pub mod model;
pub mod remote;
pub mod storage;
pub mod vault;

pub use error::{CoreError, Result};
pub use export::{
    ExportManifest, ImportConflictPolicy, ImportSummary, export_vault_to_zip_file,
};
pub use model::{
    BacklinkInfo, CreateFromTemplateInput, CreateNoteInput, DailyNoteInput, DraftRenderResult,
    EmbedDescriptor, EmbedKind, FolderNode, GraphEdge, GraphNode, KnowledgeGraph, LinkKind,
    LinkRef, MoveNoteInput, Note, NoteDetail, NoteSummary, QuickCaptureInput, SearchHit,
    SearchQuery, SnapshotEntry, TagCount, TemplateInfo, Tombstone, UpdateNoteInput, VaultOverview,
};
pub use remote::{RemoteInspector, RemotePreview};
pub use vault::Vault;
