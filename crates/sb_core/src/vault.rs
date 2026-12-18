use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{Local, NaiveDate, Utc};
use uuid::Uuid;

use crate::embeds::extract_embeds;
use crate::error::{CoreError, Result};
use crate::export::{
    ExportManifest, ImportConflictPolicy, ImportSummary, export_vault_to_dir,
    export_vault_to_zip_bytes, import_dir_into_vault, import_zip_bytes_into_vault,
};
use crate::frontmatter::dedup_tags;
use crate::index::{VaultIndex, build_folder_tree};
use crate::markdown::{build_link_lookup, extract_inline_tags, render_markdown_to_safe_html};
use crate::model::{
    CreateFromTemplateInput, CreateNoteInput, DailyNoteInput, DraftRenderResult, FolderNode,
    KnowledgeGraph, MoveNoteInput, Note, NoteDetail, QuickCaptureInput, SearchHit, SearchQuery,
    SnapshotEntry, TemplateInfo, Tombstone, UpdateNoteInput, VaultOverview,
};
use crate::storage::{VaultStorage, slugify};

/// Thread-safe Second Brain vault combining filesystem Markdown storage and SQLite FTS5 indexing.
#[derive(Clone)]
pub struct Vault {
    inner: Arc<Mutex<VaultInner>>,
}

struct VaultInner {
    storage: VaultStorage,
    index: VaultIndex,
}

impl Vault {
    /// Opens or initializes a vault at `root` and synchronizes the SQLite FTS5 index with disk.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let storage = VaultStorage::open(root)?;
        let db_path = storage.internal_dir().join("index.db");
        let mut index = VaultIndex::open(db_path)?;
        let disk_notes = storage.scan_all_notes()?;
        index.rebuild_from_notes(&disk_notes)?;

        Ok(Self {
            inner: Arc::new(Mutex::new(VaultInner { storage, index })),
        })
    }

    pub fn vault_path(&self) -> Result<PathBuf> {
        let guard = self.lock_inner()?;
        Ok(guard.storage.root().to_path_buf())
    }

    /// Re-scans all Markdown files on disk and rebuilds the SQLite index.
    pub fn reindex(&self) -> Result<usize> {
        let mut guard = self.lock_inner()?;
        let disk_notes = guard.storage.scan_all_notes()?;
        let count = disk_notes.len();
        guard.index.rebuild_from_notes(&disk_notes)?;
        Ok(count)
    }

    /// Returns folder hierarchy, note summaries, and tag counts.
    pub fn overview(&self) -> Result<VaultOverview> {
        let guard = self.lock_inner()?;
        let disk_folders = guard.storage.list_folders()?;
        let notes = guard.index.list_notes(None, None)?;
        let tags = guard.index.list_tags()?;
        let folder_tree = build_folder_tree(&disk_folders, &notes);
        Ok(VaultOverview {
            vault_path: guard.storage.root().display().to_string(),
            note_count: notes.len(),
            folders: folder_tree,
            notes,
            tags,
        })
    }

    pub fn list_notes(
        &self,
        folder_filter: Option<&str>,
        tag_filter: Option<&str>,
    ) -> Result<Vec<crate::model::NoteSummary>> {
        let guard = self.lock_inner()?;
        guard.index.list_notes(folder_filter, tag_filter)
    }

    pub fn folder_tree(&self) -> Result<FolderNode> {
        let guard = self.lock_inner()?;
        let disk_folders = guard.storage.list_folders()?;
        let notes = guard.index.list_notes(None, None)?;
        Ok(build_folder_tree(&disk_folders, &notes))
    }

    /// Creates a new note on disk and indexes it.
    pub fn create_note(&self, input: CreateNoteInput) -> Result<NoteDetail> {
        let mut guard = self.lock_inner()?;
        let title = input.title.trim();
        if title.is_empty() {
            return Err(CoreError::Validation(
                "Note title cannot be empty".to_string(),
            ));
        }

        let folder_path = VaultStorage::normalize_folder_path(&input.folder_path)?;
        if !folder_path.is_empty() {
            guard.storage.create_folder(&folder_path)?;
        }
        let slug = guard.storage.allocate_unique_slug(&folder_path, &slugify(title))?;
        let relative_path = VaultStorage::make_relative_path(&folder_path, &slug);

        let now = Utc::now();
        let tags = dedup_tags(&input.tags);
        let inline_tags = extract_inline_tags(&input.body);
        let mut combined_tags = tags.clone();
        combined_tags.extend(inline_tags.clone());
        let content_hash =
            Note::compute_content_hash(title, &folder_path, &combined_tags, &input.body);

        let mut note = Note {
            id: Uuid::new_v4(),
            title: title.to_string(),
            folder_path,
            slug,
            relative_path,
            tags,
            inline_tags,
            pinned: input.pinned,
            body: input.body,
            created_at: now,
            updated_at: now,
            content_hash,
            revision: 1,
        };

        guard.storage.write_note_file(&note)?;
        note.revision = guard.index.upsert_note(&note)?;
        build_note_detail(&guard.index, note)
    }

    /// Loads a single note and computes HTML preview, outgoing links, backlinks, and embeds.
    pub fn get_note(&self, id: Uuid) -> Result<NoteDetail> {
        let guard = self.lock_inner()?;
        let rel_path = guard
            .index
            .get_note_path_by_id(id)?
            .ok_or_else(|| CoreError::NoteNotFound(id.to_string()))?;
        let mut note = guard.storage.read_note_file(&rel_path)?;
        note.revision = guard.index.get_revision(id)?;
        build_note_detail(&guard.index, note)
    }

    /// Updates a note's title, frontmatter tags, and/or Markdown body.
    pub fn update_note(&self, id: Uuid, input: UpdateNoteInput) -> Result<NoteDetail> {
        let mut guard = self.lock_inner()?;
        let rel_path = guard
            .index
            .get_note_path_by_id(id)?
            .ok_or_else(|| CoreError::NoteNotFound(id.to_string()))?;
        let mut note = guard.storage.read_note_file(&rel_path)?;

        if let Some(title) = input.title {
            let trimmed = title.trim();
            if trimmed.is_empty() {
                return Err(CoreError::Validation(
                    "Note title cannot be empty".to_string(),
                ));
            }
            note.title = trimmed.to_string();
        }
        if let Some(tags) = input.tags {
            note.tags = dedup_tags(&tags);
        }
        if let Some(pinned) = input.pinned {
            note.pinned = pinned;
        }
        if let Some(body) = input.body {
            note.body = body;
            note.inline_tags = extract_inline_tags(&note.body);
        }

        note.updated_at = Utc::now();
        let all_tags = note.all_tags();
        note.content_hash =
            Note::compute_content_hash(&note.title, &note.folder_path, &all_tags, &note.body);

        guard.storage.write_note_file(&note)?;
        note.revision = guard.index.upsert_note(&note)?;
        build_note_detail(&guard.index, note)
    }

    /// Moves a note into another folder (and optionally renames its file slug).
    pub fn move_note(&self, id: Uuid, input: MoveNoteInput) -> Result<NoteDetail> {
        let mut guard = self.lock_inner()?;
        let old_rel = guard
            .index
            .get_note_path_by_id(id)?
            .ok_or_else(|| CoreError::NoteNotFound(id.to_string()))?;
        let mut note = guard.storage.read_note_file(&old_rel)?;

        let (new_folder, new_slug, new_rel) = guard.storage.move_note_file(
            &old_rel,
            &input.target_folder,
            input.new_slug.as_deref(),
        )?;
        note.folder_path = new_folder;
        note.slug = new_slug;
        note.relative_path = new_rel;
        note.updated_at = Utc::now();
        let all_tags = note.all_tags();
        note.content_hash =
            Note::compute_content_hash(&note.title, &note.folder_path, &all_tags, &note.body);

        guard.storage.write_note_file(&note)?;
        note.revision = guard.index.upsert_note(&note)?;
        build_note_detail(&guard.index, note)
    }

    /// Deletes a note from disk and records a sync tombstone in the index.
    pub fn delete_note(&self, id: Uuid) -> Result<()> {
        let mut guard = self.lock_inner()?;
        let rel_path = guard
            .index
            .get_note_path_by_id(id)?
            .ok_or_else(|| CoreError::NoteNotFound(id.to_string()))?;
        guard.storage.delete_note_file(&rel_path)?;
        guard.index.delete_note(id, &rel_path)?;
        Ok(())
    }

    /// Creates a nested folder path on disk.
    pub fn create_folder(&self, path: &str) -> Result<String> {
        let guard = self.lock_inner()?;
        guard.storage.create_folder(path)
    }

    /// Moves or renames a folder on disk and updates the SQLite index for all contained notes.
    pub fn move_folder(&self, source_path: &str, target_path: &str) -> Result<String> {
        let mut guard = self.lock_inner()?;
        let new_path = guard.storage.move_folder(source_path, target_path)?;
        let disk_notes = guard.storage.scan_all_notes()?;
        guard.index.rebuild_from_notes(&disk_notes)?;
        Ok(new_path)
    }

    /// Deletes a folder (recursively if requested) and refreshes the index.
    pub fn delete_folder(&self, path: &str, recursive: bool) -> Result<()> {
        let mut guard = self.lock_inner()?;
        guard.storage.delete_folder(path, recursive)?;
        let disk_notes = guard.storage.scan_all_notes()?;
        guard.index.rebuild_from_notes(&disk_notes)?;
        Ok(())
    }

    /// Searches note contents, titles, tags, and folder names via FTS5.
    pub fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>> {
        let guard = self.lock_inner()?;
        guard.index.search(query)
    }

    /// Exports the entire vault as a portable ZIP containing Markdown files and `manifest.json`.
    pub fn export_zip_bytes(&self) -> Result<Vec<u8>> {
        let guard = self.lock_inner()?;
        let notes = guard.storage.scan_all_notes()?;
        let tombstones = guard.index.list_tombstones()?;
        export_vault_to_zip_bytes(&guard.storage, &notes, &tombstones)
    }

    /// Exports the entire vault to a directory on disk.
    pub fn export_dir(&self, dest_dir: impl AsRef<Path>) -> Result<ExportManifest> {
        let guard = self.lock_inner()?;
        let notes = guard.storage.scan_all_notes()?;
        let tombstones = guard.index.list_tombstones()?;
        export_vault_to_dir(&guard.storage, &notes, &tombstones, dest_dir)
    }

    /// Imports a ZIP archive of Markdown files into the vault and refreshes the index.
    pub fn import_zip_bytes(
        &self,
        zip_bytes: &[u8],
        policy: ImportConflictPolicy,
    ) -> Result<ImportSummary> {
        let mut guard = self.lock_inner()?;
        let summary = import_zip_bytes_into_vault(&guard.storage, zip_bytes, policy)?;
        let disk_notes = guard.storage.scan_all_notes()?;
        guard.index.rebuild_from_notes(&disk_notes)?;
        Ok(summary)
    }

    /// Imports Markdown files from a directory on disk and refreshes the index.
    pub fn import_dir(
        &self,
        src_dir: impl AsRef<Path>,
        policy: ImportConflictPolicy,
    ) -> Result<ImportSummary> {
        let mut guard = self.lock_inner()?;
        let summary = import_dir_into_vault(&guard.storage, src_dir, policy)?;
        let disk_notes = guard.storage.scan_all_notes()?;
        guard.index.rebuild_from_notes(&disk_notes)?;
        Ok(summary)
    }

    /// Explicitly saves a remote page HTML snapshot ONLY when the user opts in.
    pub fn save_remote_snapshot(&self, url: &str, html: &str) -> Result<PathBuf> {
        let guard = self.lock_inner()?;
        guard.storage.save_remote_snapshot(url, html)
    }

    /// Lists all explicitly saved offline snapshots.
    pub fn list_snapshots(&self) -> Result<Vec<SnapshotEntry>> {
        let guard = self.lock_inner()?;
        guard.storage.list_snapshots()
    }

    /// Reads an explicitly saved offline snapshot HTML file.
    pub fn read_snapshot(&self, filename: &str) -> Result<String> {
        let guard = self.lock_inner()?;
        guard.storage.read_snapshot(filename)
    }

    /// Deletes an explicitly saved offline snapshot file.
    pub fn delete_snapshot(&self, filename: &str) -> Result<()> {
        let guard = self.lock_inner()?;
        guard.storage.delete_snapshot(filename)
    }

    /// Renders unsaved Markdown draft text into sanitized HTML, resolved links, and embeds.
    pub fn render_draft_preview(&self, folder_path: &str, body: &str) -> Result<DraftRenderResult> {
        let guard = self.lock_inner()?;
        let norm_folder = VaultStorage::normalize_folder_path(folder_path)?;
        let outgoing_links = guard.index.resolve_links_for_draft(&norm_folder, body)?;
        let lookup = build_link_lookup(&outgoing_links);
        let html_preview = render_markdown_to_safe_html(body, &lookup);
        let embeds = extract_embeds(body);
        Ok(DraftRenderResult {
            html_preview,
            outgoing_links,
            embeds,
        })
    }

    /// Builds the vault knowledge graph (nodes + directed link edges).
    pub fn knowledge_graph(
        &self,
        folder_filter: Option<&str>,
        tag_filter: Option<&str>,
    ) -> Result<KnowledgeGraph> {
        let guard = self.lock_inner()?;
        guard.index.build_knowledge_graph(folder_filter, tag_filter)
    }

    /// Opens or creates today's (or a specified `YYYY-MM-DD`) Daily Note under `daily/`.
    pub fn open_or_create_daily_note(&self, input: DailyNoteInput) -> Result<NoteDetail> {
        let date_str = match input.date {
            Some(ref d) if !d.trim().is_empty() => {
                let parsed = NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").map_err(|_| {
                    CoreError::Validation(format!("Invalid date '{d}'; expected YYYY-MM-DD"))
                })?;
                parsed.format("%Y-%m-%d").to_string()
            }
            _ => Local::now().date_naive().format("%Y-%m-%d").to_string(),
        };

        let target_rel = format!("daily/{date_str}.md");
        {
            let guard = self.lock_inner()?;
            let notes = guard.index.list_notes(Some("daily"), None)?;
            if let Some(existing) = notes.into_iter().find(|n| n.relative_path == target_rel) {
                let mut note = guard.storage.read_note_file(&existing.relative_path)?;
                note.revision = guard.index.get_revision(existing.id)?;
                return build_note_detail(&guard.index, note);
            }
        }

        // Check if a `templates/daily.md` template exists
        let (body, extra_tags) = self.load_daily_template_or_default(&date_str)?;
        let mut tags = vec!["daily".to_string()];
        tags.extend(extra_tags);

        self.create_note(CreateNoteInput {
            title: date_str,
            folder_path: "daily".to_string(),
            tags,
            pinned: false,
            body,
        })
    }

    /// Lists starter Markdown templates stored under `templates/`.
    pub fn list_templates(&self) -> Result<Vec<TemplateInfo>> {
        let guard = self.lock_inner()?;
        let notes = guard.index.list_notes(Some("templates"), None)?;
        Ok(notes
            .into_iter()
            .map(|n| TemplateInfo {
                id: n.id,
                title: n.title,
                relative_path: n.relative_path,
                tags: n.tags,
            })
            .collect())
    }

    /// Creates a new note from an existing template, expanding `{{date}}` and `{{title}}`.
    pub fn create_note_from_template(&self, input: CreateFromTemplateInput) -> Result<NoteDetail> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(CoreError::Validation(
                "Note title cannot be empty".to_string(),
            ));
        }
        let template_note = {
            let guard = self.lock_inner()?;
            let rel_path = guard
                .index
                .get_note_path_by_id(input.template_id)?
                .ok_or_else(|| CoreError::NoteNotFound(input.template_id.to_string()))?;
            guard.storage.read_note_file(&rel_path)?
        };

        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        let expanded_body = expand_template_vars(&template_note.body, title, &today);
        self.create_note(CreateNoteInput {
            title: title.to_string(),
            folder_path: input.folder_path,
            tags: template_note.tags,
            pinned: false,
            body: expanded_body,
        })
    }

    /// Appends a timestamped quick-capture entry to today's Daily Note or `inbox.md`.
    pub fn quick_capture(&self, input: QuickCaptureInput) -> Result<NoteDetail> {
        let text = input.text.trim();
        if text.is_empty() {
            return Err(CoreError::Validation(
                "Capture text cannot be empty".to_string(),
            ));
        }
        let target = input.target.as_deref().unwrap_or("daily");
        let now_local = Local::now();

        let (note_id, existing_body, line) = if target.eq_ignore_ascii_case("inbox") {
            let stamp = now_local.format("%Y-%m-%d %H:%M");
            let detail = self.open_or_create_inbox_note()?;
            (
                detail.note.id,
                detail.note.body,
                format!("- {stamp} — {text}"),
            )
        } else {
            let stamp = now_local.format("%H:%M");
            let detail = self.open_or_create_daily_note(DailyNoteInput::default())?;
            (
                detail.note.id,
                detail.note.body,
                format!("- {stamp} — {text}"),
            )
        };

        let separator = if existing_body.ends_with('\n') || existing_body.is_empty() {
            ""
        } else {
            "\n"
        };
        let updated_body = format!("{existing_body}{separator}{line}\n");
        self.update_note(
            note_id,
            UpdateNoteInput {
                body: Some(updated_body),
                ..Default::default()
            },
        )
    }

    fn load_daily_template_or_default(&self, date_str: &str) -> Result<(String, Vec<String>)> {
        let guard = self.lock_inner()?;
        if let Ok(tpl) = guard.storage.read_note_file("templates/daily.md") {
            return Ok((expand_template_vars(&tpl.body, date_str, date_str), tpl.tags));
        }
        Ok((
            format!("# {date_str}\n\n## Focus\n- [ ] \n\n## Notes\n"),
            Vec::new(),
        ))
    }

    fn open_or_create_inbox_note(&self) -> Result<NoteDetail> {
        {
            let guard = self.lock_inner()?;
            let notes = guard.index.list_notes(None, None)?;
            if let Some(existing) = notes.into_iter().find(|n| n.relative_path == "inbox.md") {
                let mut note = guard.storage.read_note_file(&existing.relative_path)?;
                note.revision = guard.index.get_revision(existing.id)?;
                return build_note_detail(&guard.index, note);
            }
        }
        self.create_note(CreateNoteInput {
            title: "Inbox".to_string(),
            folder_path: String::new(),
            tags: vec!["inbox".to_string()],
            pinned: false,
            body: "# Inbox\n\n".to_string(),
        })
    }

    /// Returns recorded deletion tombstones for future sync.
    pub fn list_tombstones(&self) -> Result<Vec<Tombstone>> {
        let guard = self.lock_inner()?;
        guard.index.list_tombstones()
    }

    fn lock_inner(&self) -> Result<std::sync::MutexGuard<'_, VaultInner>> {
        self.inner
            .lock()
            .map_err(|_| CoreError::Validation("Vault lock poisoned".to_string()))
    }
}

fn expand_template_vars(template_body: &str, title: &str, date_str: &str) -> String {
    template_body
        .replace("{{title}}", title)
        .replace("{{date}}", date_str)
}

fn build_note_detail(index: &VaultIndex, note: Note) -> Result<NoteDetail> {
    let all_tags = note.all_tags();
    let outgoing_links = index.get_outgoing_links(note.id)?;
    let backlinks = index.get_backlinks(note.id)?;
    let lookup = build_link_lookup(&outgoing_links);
    let html_preview = render_markdown_to_safe_html(&note.body, &lookup);
    let embeds = extract_embeds(&note.body);
    Ok(NoteDetail {
        note,
        all_tags,
        html_preview,
        outgoing_links,
        backlinks,
        embeds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn end_to_end_vault_notes_folders_backlinks_move_and_search() {
        let dir = tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();

        vault.create_folder("projects/rust").unwrap();
        vault.create_folder("archive").unwrap();

        let target = vault
            .create_note(CreateNoteInput {
                title: "Knowledge Graph".to_string(),
                folder_path: "projects/rust".to_string(),
                tags: vec!["graph".to_string()],
                body: "# Knowledge Graph\n\nNodes and edges.".to_string(),
                ..Default::default()
            })
            .unwrap();

        let source = vault
            .create_note(CreateNoteInput {
                title: "Daily Note".to_string(),
                folder_path: "".to_string(),
                tags: vec!["journal".to_string()],
                body: "Connected to [[Knowledge Graph]] #daily\n\n@[embed](https://youtu.be/dQw4w9WgXcQ)".to_string(),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(source.outgoing_links.len(), 1);
        assert_eq!(source.outgoing_links[0].resolved_note_id, Some(target.note.id));
        assert_eq!(source.embeds.len(), 1);

        let reloaded_target = vault.get_note(target.note.id).unwrap();
        assert_eq!(reloaded_target.backlinks.len(), 1);
        assert_eq!(reloaded_target.backlinks[0].source_id, source.note.id);

        // Move target note to archive and verify backlinks remain intact
        let moved = vault
            .move_note(
                target.note.id,
                MoveNoteInput {
                    target_folder: "archive".to_string(),
                    new_slug: None,
                },
            )
            .unwrap();
        assert_eq!(moved.note.folder_path, "archive");
        assert_eq!(moved.backlinks.len(), 1);

        // Search across new folder name
        let hits = vault
            .search(&SearchQuery {
                query: "archive".to_string(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, target.note.id);

        // Delete source note and verify tombstone is recorded
        vault.delete_note(source.note.id).unwrap();
        let tombstones = vault.list_tombstones().unwrap();
        assert_eq!(tombstones.len(), 1);
        assert_eq!(tombstones[0].note_id, source.note.id);
    }

    #[test]
    fn moves_folder_with_nested_notes_and_only_stores_snapshot_on_opt_in() {
        let dir = tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault.create_folder("drafts/2026").unwrap();

        let note = vault
            .create_note(CreateNoteInput {
                title: "Design".to_string(),
                folder_path: "drafts/2026".to_string(),
                tags: vec![],
                body: "See https://example.com/schedule".to_string(),
                ..Default::default()
            })
            .unwrap();

        // Remote links never create snapshots automatically
        let snapshots_dir = dir.path().join(".second-brain").join("snapshots");
        assert!(!snapshots_dir.exists());

        // Move folder and verify note folder path updates
        vault.move_folder("drafts/2026", "published/2026").unwrap();
        let reloaded = vault.get_note(note.note.id).unwrap();
        assert_eq!(reloaded.note.folder_path, "published/2026");

        // Opt-in snapshot explicitly saves to .second-brain/snapshots
        let saved = vault
            .save_remote_snapshot("https://example.com/schedule", "<html>ok</html>")
            .unwrap();
        assert!(saved.exists());

        let snaps = vault.list_snapshots().unwrap();
        assert_eq!(snaps.len(), 1);
        let html = vault.read_snapshot(&snaps[0].filename).unwrap();
        assert_eq!(html, "<html>ok</html>");
        vault.delete_snapshot(&snaps[0].filename).unwrap();
        assert!(vault.list_snapshots().unwrap().is_empty());
    }

    #[test]
    fn daily_notes_templates_quick_capture_pinning_and_graph() {
        let dir = tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();

        // Create a template under templates/
        let tpl = vault
            .create_note(CreateNoteInput {
                title: "Meeting".to_string(),
                folder_path: "templates".to_string(),
                tags: vec!["meeting".to_string()],
                body: "# {{title}} ({{date}})\n\nAttendees:\n- \n".to_string(),
                ..Default::default()
            })
            .unwrap();

        let templates = vault.list_templates().unwrap();
        assert_eq!(templates.len(), 1);
        assert_eq!(templates[0].id, tpl.note.id);

        let created_from_tpl = vault
            .create_note_from_template(CreateFromTemplateInput {
                template_id: tpl.note.id,
                title: "Sync Kickoff".to_string(),
                folder_path: "work".to_string(),
            })
            .unwrap();
        assert!(created_from_tpl.note.body.contains("# Sync Kickoff ("));

        // Daily note idempotency
        let d1 = vault
            .open_or_create_daily_note(DailyNoteInput {
                date: Some("2026-12-17".to_string()),
            })
            .unwrap();
        let d2 = vault
            .open_or_create_daily_note(DailyNoteInput {
                date: Some("2026-12-17".to_string()),
            })
            .unwrap();
        assert_eq!(d1.note.id, d2.note.id);
        assert_eq!(d1.note.folder_path, "daily");

        // Quick capture to inbox & link to Sync Kickoff
        let captured = vault
            .quick_capture(QuickCaptureInput {
                text: "Review [[Sync Kickoff]]".to_string(),
                target: Some("inbox".to_string()),
            })
            .unwrap();
        assert!(captured.note.body.contains("Review [[Sync Kickoff]]"));

        // Pin Inbox and verify it sorts first
        vault
            .update_note(
                captured.note.id,
                UpdateNoteInput {
                    pinned: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        let list = vault.list_notes(None, None).unwrap();
        assert_eq!(list[0].id, captured.note.id);
        assert!(list[0].pinned);

        // Knowledge graph reflects edge from Inbox -> Sync Kickoff
        let graph = vault.knowledge_graph(None, None).unwrap();
        assert!(
            graph
                .edges
                .iter()
                .any(|e| e.source == captured.note.id && e.target == created_from_tpl.note.id)
        );

        // Draft preview resolves wiki links without saving
        let draft = vault
            .render_draft_preview("", "Drafting [[Sync Kickoff]]")
            .unwrap();
        assert!(draft.html_preview.contains("data-note-id="));
        assert_eq!(draft.outgoing_links.len(), 1);
        assert_eq!(
            draft.outgoing_links[0].resolved_note_id,
            Some(created_from_tpl.note.id)
        );
    }
}
