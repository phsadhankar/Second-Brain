use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use walkdir::WalkDir;

use crate::error::{CoreError, Result};
use crate::frontmatter::{NoteFrontmatter, parse_markdown_document, serialize_markdown_document};
use crate::markdown::extract_inline_tags;
use crate::model::{Note, SnapshotEntry};

pub const INTERNAL_DIR_NAME: &str = ".second-brain";

/// Filesystem storage manager for Markdown notes and nested folders.
#[derive(Debug, Clone)]
pub struct VaultStorage {
    root: PathBuf,
}

impl VaultStorage {
    /// Opens or initializes a vault directory on disk.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root_path = root.as_ref().to_path_buf();
        fs::create_dir_all(&root_path)?;
        fs::create_dir_all(root_path.join(INTERNAL_DIR_NAME))?;
        Ok(Self { root: root_path })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn internal_dir(&self) -> PathBuf {
        self.root.join(INTERNAL_DIR_NAME)
    }

    pub fn snapshots_dir(&self) -> PathBuf {
        self.internal_dir().join("snapshots")
    }

    /// Normalizes a relative folder path (e.g. `"/projects//rust/"` -> `"projects/rust"`).
    /// Rejects traversal (`..`), Windows backslashes/drive prefixes, or reserved `.second-brain`.
    pub fn normalize_folder_path(raw: &str) -> Result<String> {
        let replaced = raw.trim().replace('\\', "/");
        let trimmed = replaced.trim_matches('/');
        if trimmed.is_empty() {
            return Ok(String::new());
        }

        let mut parts = Vec::new();
        for seg in trimmed.split('/') {
            let seg = seg.trim();
            if seg.is_empty() {
                continue;
            }
            if seg == "." || seg == ".." || seg == INTERNAL_DIR_NAME || seg.starts_with('.') {
                return Err(CoreError::InvalidPath(format!(
                    "Illegal folder segment '{seg}' in '{raw}'"
                )));
            }
            if seg.contains('\0') {
                return Err(CoreError::InvalidPath("Null byte in path".to_string()));
            }
            parts.push(seg);
        }
        Ok(parts.join("/"))
    }

    /// Validates a note slug (filename stem without `.md`).
    pub fn validate_slug(slug: &str) -> Result<String> {
        let trimmed = slug.trim().trim_end_matches(".md");
        if trimmed.is_empty()
            || trimmed == "."
            || trimmed == ".."
            || trimmed.contains('/')
            || trimmed.contains('\\')
            || trimmed.contains('\0')
            || trimmed.starts_with('.')
        {
            return Err(CoreError::InvalidPath(format!(
                "Invalid note slug '{slug}'"
            )));
        }
        Ok(trimmed.to_string())
    }

    /// Computes relative path `"folder/slug.md"` or `"slug.md"`.
    pub fn make_relative_path(folder_path: &str, slug: &str) -> String {
        if folder_path.is_empty() {
            format!("{slug}.md")
        } else {
            format!("{folder_path}/{slug}.md")
        }
    }

    /// Resolves a normalized relative path safely inside the vault root.
    pub fn resolve_safe_path(&self, rel_path: &str) -> Result<PathBuf> {
        let path = Path::new(rel_path);
        if path.is_absolute() {
            return Err(CoreError::InvalidPath(
                "Absolute paths are not allowed".to_string(),
            ));
        }
        for comp in path.components() {
            match comp {
                Component::Normal(os) => {
                    let s = os.to_string_lossy();
                    if s == INTERNAL_DIR_NAME || s.starts_with('.') {
                        return Err(CoreError::InvalidPath(format!(
                            "Reserved segment '{s}'"
                        )));
                    }
                }
                _ => {
                    return Err(CoreError::InvalidPath(format!(
                        "Unsafe path component in '{rel_path}'"
                    )));
                }
            }
        }
        Ok(self.root.join(path))
    }

    /// Lists all normalized folder paths currently on disk (excluding root `""`).
    pub fn list_folders(&self) -> Result<Vec<String>> {
        let mut folders = BTreeSet::new();
        for entry in WalkDir::new(&self.root)
            .min_depth(1)
            .into_iter()
            .filter_entry(|e| !is_hidden_entry(e))
        {
            let entry = entry.map_err(|e| CoreError::Io(e.into()))?;
            if entry.file_type().is_dir() {
                let rel = entry
                    .path()
                    .strip_prefix(&self.root)
                    .map_err(|e| CoreError::InvalidPath(e.to_string()))?;
                let norm = rel.to_string_lossy().replace('\\', "/");
                if !norm.is_empty() {
                    folders.insert(norm);
                }
            }
        }
        Ok(folders.into_iter().collect())
    }

    /// Creates a folder (and missing parent folders).
    pub fn create_folder(&self, folder_path: &str) -> Result<String> {
        let norm = Self::normalize_folder_path(folder_path)?;
        if norm.is_empty() {
            return Err(CoreError::Validation(
                "Folder path cannot be empty".to_string(),
            ));
        }
        let abs = self.resolve_safe_path(&norm)?;
        fs::create_dir_all(abs)?;
        Ok(norm)
    }

    /// Renames or moves a folder (and all nested notes/subfolders) to `target_path`.
    pub fn move_folder(&self, source_path: &str, target_path: &str) -> Result<String> {
        let src = Self::normalize_folder_path(source_path)?;
        let dst = Self::normalize_folder_path(target_path)?;
        if src.is_empty() || dst.is_empty() {
            return Err(CoreError::Validation(
                "Source and destination folder paths must be non-empty".to_string(),
            ));
        }
        if src == dst {
            return Ok(dst);
        }
        if dst.starts_with(&format!("{src}/")) {
            return Err(CoreError::Validation(
                "Cannot move a folder inside itself".to_string(),
            ));
        }
        let abs_src = self.resolve_safe_path(&src)?;
        let abs_dst = self.resolve_safe_path(&dst)?;
        if !abs_src.exists() {
            return Err(CoreError::FolderNotFound(src));
        }
        if abs_dst.exists() {
            return Err(CoreError::AlreadyExists(dst));
        }
        if let Some(parent) = abs_dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(abs_src, abs_dst)?;
        Ok(dst)
    }

    /// Deletes a folder. Fails if non-empty unless `recursive` is true.
    pub fn delete_folder(&self, folder_path: &str, recursive: bool) -> Result<()> {
        let norm = Self::normalize_folder_path(folder_path)?;
        if norm.is_empty() {
            return Err(CoreError::Validation(
                "Cannot delete vault root".to_string(),
            ));
        }
        let abs = self.resolve_safe_path(&norm)?;
        if !abs.exists() {
            return Err(CoreError::FolderNotFound(norm));
        }
        if recursive {
            fs::remove_dir_all(abs)?;
        } else {
            fs::remove_dir(abs)?;
        }
        Ok(())
    }

    /// Scans all `.md` files in the vault and parses them into `Note` values.
    pub fn scan_all_notes(&self) -> Result<Vec<Note>> {
        let mut notes = Vec::new();
        for entry in WalkDir::new(&self.root)
            .min_depth(1)
            .into_iter()
            .filter_entry(|e| !is_hidden_entry(e))
        {
            let entry = entry.map_err(|e| CoreError::Io(e.into()))?;
            if entry.file_type().is_file()
                && entry
                    .path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            {
                let rel = entry
                    .path()
                    .strip_prefix(&self.root)
                    .map_err(|e| CoreError::InvalidPath(e.to_string()))?;
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                notes.push(self.read_note_file(&rel_str)?);
            }
        }
        Ok(notes)
    }

    /// Reads and parses a single `.md` note from its vault-relative path.
    pub fn read_note_file(&self, relative_path: &str) -> Result<Note> {
        let abs = self.resolve_safe_path(relative_path)?;
        if !abs.exists() {
            return Err(CoreError::NoteNotFound(relative_path.to_string()));
        }
        let raw = fs::read_to_string(&abs)?;
        let (folder_path, slug) = split_relative_path(relative_path)?;
        let fallback_title = title_from_slug(&slug);
        let (fm, body, had_fm) = parse_markdown_document(&raw, &fallback_title)?;

        // If external markdown file lacked frontmatter, backfill canonical frontmatter immediately
        if !had_fm {
            let serialized = serialize_markdown_document(&fm, &body)?;
            fs::write(&abs, serialized)?;
        }

        let inline_tags = extract_inline_tags(&body);
        let mut all_tags = fm.tags.clone();
        all_tags.extend(inline_tags.clone());
        let content_hash = Note::compute_content_hash(&fm.title, &folder_path, &all_tags, &body);

        Ok(Note {
            id: fm.id,
            title: fm.title,
            folder_path,
            slug,
            relative_path: relative_path.to_string(),
            tags: fm.tags,
            inline_tags,
            pinned: fm.pinned,
            body,
            created_at: fm.created_at,
            updated_at: fm.updated_at,
            content_hash,
            revision: 1,
        })
    }

    /// Writes a note to disk (creating parent folders as needed).
    pub fn write_note_file(&self, note: &Note) -> Result<()> {
        let abs = self.resolve_safe_path(&note.relative_path)?;
        if let Some(parent) = abs.parent() {
            fs::create_dir_all(parent)?;
        }
        let fm = NoteFrontmatter {
            id: note.id,
            title: note.title.clone(),
            tags: note.tags.clone(),
            pinned: note.pinned,
            created_at: note.created_at,
            updated_at: note.updated_at,
        };
        let serialized = serialize_markdown_document(&fm, &note.body)?;
        // Atomic-ish write via temp file in same directory + rename
        let tmp_name = format!(".tmp-{}.md", note.id);
        let tmp_path = abs
            .parent()
            .unwrap_or(&self.root)
            .join(tmp_name);
        fs::write(&tmp_path, serialized)?;
        fs::rename(tmp_path, abs)?;
        Ok(())
    }

    /// Moves a note file to `target_folder` (and optionally a new slug), returning updated `(folder_path, slug, relative_path)`.
    pub fn move_note_file(
        &self,
        old_relative_path: &str,
        target_folder: &str,
        desired_slug: Option<&str>,
    ) -> Result<(String, String, String)> {
        let norm_folder = Self::normalize_folder_path(target_folder)?;
        let (_, current_slug) = split_relative_path(old_relative_path)?;
        let base_slug = match desired_slug {
            Some(s) if !s.trim().is_empty() => slugify(s),
            _ => current_slug,
        };
        let abs_old = self.resolve_safe_path(old_relative_path)?;
        if !abs_old.exists() {
            return Err(CoreError::NoteNotFound(old_relative_path.to_string()));
        }

        let target_rel_same = Self::make_relative_path(&norm_folder, &base_slug);
        if target_rel_same == old_relative_path {
            return Ok((norm_folder, base_slug, target_rel_same));
        }

        let final_slug = self.allocate_unique_slug(&norm_folder, &base_slug)?;
        let new_rel = Self::make_relative_path(&norm_folder, &final_slug);
        let abs_new = self.resolve_safe_path(&new_rel)?;
        if let Some(parent) = abs_new.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(abs_old, abs_new)?;
        Ok((norm_folder, final_slug, new_rel))
    }

    /// Deletes a note file from disk.
    pub fn delete_note_file(&self, relative_path: &str) -> Result<()> {
        let abs = self.resolve_safe_path(relative_path)?;
        if !abs.exists() {
            return Err(CoreError::NoteNotFound(relative_path.to_string()));
        }
        fs::remove_file(abs)?;
        Ok(())
    }

    /// Allocates a collision-free slug inside `folder_path`.
    pub fn allocate_unique_slug(&self, folder_path: &str, desired_slug: &str) -> Result<String> {
        let base = Self::validate_slug(&slugify(desired_slug))?;
        let mut candidate = base.clone();
        let mut counter = 2usize;
        loop {
            let rel = Self::make_relative_path(folder_path, &candidate);
            let abs = self.resolve_safe_path(&rel)?;
            if !abs.exists() {
                return Ok(candidate);
            }
            candidate = format!("{base}-{counter}");
            counter += 1;
        }
    }

    /// Explicitly saves a remote page snapshot ONLY when requested by the user.
    pub fn save_remote_snapshot(&self, url: &str, content: &str) -> Result<PathBuf> {
        let dir = self.snapshots_dir();
        fs::create_dir_all(&dir)?;
        let stamp = Utc::now().format("%Y%m%dT%H%M%SZ");
        let safe_name = slugify(url);
        let trimmed: String = safe_name.chars().take(60).collect();
        let filename = format!("{stamp}-{trimmed}.html");
        let path = dir.join(filename);
        fs::write(&path, content)?;
        Ok(path)
    }

    /// Lists all explicitly saved offline snapshots (never populated automatically).
    pub fn list_snapshots(&self) -> Result<Vec<SnapshotEntry>> {
        let dir = self.snapshots_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        for item in fs::read_dir(dir)? {
            let entry = item?;
            let meta = entry.metadata()?;
            if !meta.is_file() {
                continue;
            }
            let filename = entry.file_name().to_string_lossy().to_string();
            if !filename.ends_with(".html") {
                continue;
            }
            let created_at = meta
                .modified()
                .ok()
                .map(chrono::DateTime::<Utc>::from)
                .unwrap_or_else(Utc::now);
            entries.push(SnapshotEntry {
                filename,
                created_at,
                size_bytes: meta.len(),
            });
        }
        entries.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        Ok(entries)
    }

    /// Reads an explicitly saved offline snapshot HTML file safely.
    pub fn read_snapshot(&self, filename: &str) -> Result<String> {
        let path = self.resolve_snapshot_path(filename)?;
        if !path.exists() {
            return Err(CoreError::NoteNotFound(format!("Snapshot '{filename}'")));
        }
        Ok(fs::read_to_string(path)?)
    }

    /// Deletes an explicitly saved offline snapshot file.
    pub fn delete_snapshot(&self, filename: &str) -> Result<()> {
        let path = self.resolve_snapshot_path(filename)?;
        if !path.exists() {
            return Err(CoreError::NoteNotFound(format!("Snapshot '{filename}'")));
        }
        fs::remove_file(path)?;
        Ok(())
    }

    fn resolve_snapshot_path(&self, filename: &str) -> Result<PathBuf> {
        if filename.is_empty()
            || filename.contains('/')
            || filename.contains('\\')
            || filename.contains("..")
            || !filename.ends_with(".html")
        {
            return Err(CoreError::InvalidPath(format!(
                "Invalid snapshot filename '{filename}'"
            )));
        }
        Ok(self.snapshots_dir().join(filename))
    }
}

fn is_hidden_entry(entry: &walkdir::DirEntry) -> bool {
    entry
        .file_name()
        .to_str()
        .is_some_and(|s| s.starts_with('.'))
}

pub fn split_relative_path(relative_path: &str) -> Result<(String, String)> {
    let clean = relative_path.replace('\\', "/");
    let without_ext = clean.strip_suffix(".md").ok_or_else(|| {
        CoreError::InvalidPath(format!("Note path must end with .md: '{relative_path}'"))
    })?;
    if let Some((folder, slug)) = without_ext.rsplit_once('/') {
        let norm_folder = VaultStorage::normalize_folder_path(folder)?;
        let valid_slug = VaultStorage::validate_slug(slug)?;
        Ok((norm_folder, valid_slug))
    } else {
        let valid_slug = VaultStorage::validate_slug(without_ext)?;
        Ok((String::new(), valid_slug))
    }
}

/// Converts an arbitrary title string into a safe, readable filename slug.
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "untitled".to_string()
    } else {
        out
    }
}

fn title_from_slug(slug: &str) -> String {
    slug.split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn rejects_path_traversal() {
        assert!(VaultStorage::normalize_folder_path("../secrets").is_err());
        assert!(VaultStorage::normalize_folder_path("a/../../b").is_err());
        assert!(VaultStorage::normalize_folder_path(".second-brain").is_err());
        assert_eq!(
            VaultStorage::normalize_folder_path("/projects//rust/").unwrap(),
            "projects/rust"
        );
    }

    #[test]
    fn creates_folders_writes_and_moves_notes() {
        let dir = tempdir().unwrap();
        let storage = VaultStorage::open(dir.path()).unwrap();
        storage.create_folder("work/2026").unwrap();
        storage.create_folder("archive").unwrap();

        let now = Utc::now();
        let note = Note {
            id: uuid::Uuid::new_v4(),
            title: "Sprint Notes".to_string(),
            folder_path: "work/2026".to_string(),
            slug: "sprint-notes".to_string(),
            relative_path: "work/2026/sprint-notes.md".to_string(),
            tags: vec!["work".to_string()],
            inline_tags: vec![],
            pinned: false,
            body: "# Sprint\n\nDone.".to_string(),
            created_at: now,
            updated_at: now,
            content_hash: "abc".to_string(),
            revision: 1,
        };
        storage.write_note_file(&note).unwrap();
        let (folder, slug, rel) = storage
            .move_note_file(&note.relative_path, "archive", None)
            .unwrap();
        assert_eq!(folder, "archive");
        assert_eq!(slug, "sprint-notes");
        assert_eq!(rel, "archive/sprint-notes.md");

        let read_back = storage.read_note_file(&rel).unwrap();
        assert_eq!(read_back.id, note.id);
        assert_eq!(read_back.folder_path, "archive");
    }
}
