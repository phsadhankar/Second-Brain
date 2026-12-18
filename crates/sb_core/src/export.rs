use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{CoreError, Result};
use crate::frontmatter::parse_markdown_document;
use crate::model::{Note, Tombstone};
use crate::storage::{VaultStorage, slugify, split_relative_path};

pub const EXPORT_FORMAT_NAME: &str = "second-brain-open-vault";
pub const EXPORT_FORMAT_VERSION: u32 = 1;

/// Portable manifest included in open exports for tooling and future sync interoperability.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportManifest {
    pub format: String,
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    pub folders: Vec<String>,
    pub notes: Vec<ExportNoteEntry>,
    #[serde(default)]
    pub tombstones: Vec<Tombstone>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportNoteEntry {
    pub id: Uuid,
    pub title: String,
    pub relative_path: String,
    pub tags: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub content_hash: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImportConflictPolicy {
    #[default]
    KeepBoth,
    Overwrite,
    SkipExisting,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSummary {
    pub imported_notes: usize,
    pub skipped_notes: usize,
    pub created_folders: usize,
}

/// Exports the vault (all `.md` files, nested folders, and `manifest.json`) into ZIP bytes.
pub fn export_vault_to_zip_bytes(
    storage: &VaultStorage,
    notes: &[Note],
    tombstones: &[Tombstone],
) -> Result<Vec<u8>> {
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buffer);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let folders = storage.list_folders()?;
        for folder in &folders {
            let dir_entry = format!("{folder}/");
            writer.add_directory(dir_entry, options)?;
        }

        let mut entries = Vec::with_capacity(notes.len());
        for note in notes {
            let abs = storage.resolve_safe_path(&note.relative_path)?;
            let raw = fs::read(&abs)?;
            writer.start_file(&note.relative_path, options)?;
            writer.write_all(&raw)?;

            entries.push(ExportNoteEntry {
                id: note.id,
                title: note.title.clone(),
                relative_path: note.relative_path.clone(),
                tags: note.all_tags(),
                created_at: note.created_at,
                updated_at: note.updated_at,
                content_hash: note.content_hash.clone(),
            });
        }

        let manifest = ExportManifest {
            format: EXPORT_FORMAT_NAME.to_string(),
            version: EXPORT_FORMAT_VERSION,
            exported_at: Utc::now(),
            folders,
            notes: entries,
            tombstones: tombstones.to_vec(),
        };
        let manifest_json = serde_json::to_vec_pretty(&manifest)?;
        writer.start_file("manifest.json", options)?;
        writer.write_all(&manifest_json)?;
        writer.finish()?;
    }
    Ok(buffer.into_inner())
}

/// Exports the vault to an open directory on disk (`manifest.json` + Markdown files).
pub fn export_vault_to_dir(
    storage: &VaultStorage,
    notes: &[Note],
    tombstones: &[Tombstone],
    dest_dir: impl AsRef<Path>,
) -> Result<ExportManifest> {
    let dest = dest_dir.as_ref();
    fs::create_dir_all(dest)?;

    let folders = storage.list_folders()?;
    for folder in &folders {
        fs::create_dir_all(dest.join(folder))?;
    }

    let mut entries = Vec::with_capacity(notes.len());
    for note in notes {
        let src = storage.resolve_safe_path(&note.relative_path)?;
        let dst = dest.join(&note.relative_path);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src, dst)?;
        entries.push(ExportNoteEntry {
            id: note.id,
            title: note.title.clone(),
            relative_path: note.relative_path.clone(),
            tags: note.all_tags(),
            created_at: note.created_at,
            updated_at: note.updated_at,
            content_hash: note.content_hash.clone(),
        });
    }

    let manifest = ExportManifest {
        format: EXPORT_FORMAT_NAME.to_string(),
        version: EXPORT_FORMAT_VERSION,
        exported_at: Utc::now(),
        folders,
        notes: entries,
        tombstones: tombstones.to_vec(),
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    fs::write(dest.join("manifest.json"), manifest_json)?;
    Ok(manifest)
}

/// Imports notes and nested folders from a ZIP archive into `storage`.
/// Protects against Zip-Slip path traversal and rejects malformed paths.
pub fn import_zip_bytes_into_vault(
    storage: &VaultStorage,
    zip_bytes: &[u8],
    policy: ImportConflictPolicy,
) -> Result<ImportSummary> {
    let cursor = Cursor::new(zip_bytes);
    let mut archive = ZipArchive::new(cursor)?;
    let mut summary = ImportSummary {
        imported_notes: 0,
        skipped_notes: 0,
        created_folders: 0,
    };
    let mut created_folder_set = BTreeSet::new();

    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let Some(enclosed) = file.enclosed_name() else {
            let entry_name = file
                .name()
                .unwrap_or(std::borrow::Cow::Borrowed("<invalid-utf8>"));
            return Err(CoreError::InvalidPath(format!(
                "Unsafe zip entry path: {entry_name}"
            )));
        };
        let rel_str = enclosed.to_string_lossy().replace('\\', "/");
        if rel_str.is_empty() || rel_str == "manifest.json" || rel_str.starts_with('.') {
            continue;
        }

        if file.is_dir() {
            let trimmed = rel_str.trim_end_matches('/');
            if !trimmed.is_empty()
                && let Ok(norm) = VaultStorage::normalize_folder_path(trimmed)
                && !norm.is_empty()
            {
                let abs = storage.resolve_safe_path(&norm)?;
                if !abs.exists() {
                    fs::create_dir_all(abs)?;
                    created_folder_set.insert(norm);
                }
            }
            continue;
        }

        if !rel_str.to_ascii_lowercase().ends_with(".md") {
            continue;
        }

        // Guard against excessively large single markdown entries (32 MiB)
        if file.size() > 32 * 1024 * 1024 {
            return Err(CoreError::Validation(format!(
                "Imported file '{rel_str}' exceeds 32 MiB limit"
            )));
        }
        let mut content = String::new();
        file.read_to_string(&mut content)?;
        import_single_markdown_file(
            storage,
            &rel_str,
            &content,
            policy,
            &mut summary,
            &mut created_folder_set,
        )?;
    }

    summary.created_folders = created_folder_set.len();
    Ok(summary)
}

/// Imports plain Markdown files (with or without YAML frontmatter) from an external directory.
pub fn import_dir_into_vault(
    storage: &VaultStorage,
    src_dir: impl AsRef<Path>,
    policy: ImportConflictPolicy,
) -> Result<ImportSummary> {
    let src_root = src_dir.as_ref();
    if !src_root.is_dir() {
        return Err(CoreError::FolderNotFound(src_root.display().to_string()));
    }

    let mut summary = ImportSummary {
        imported_notes: 0,
        skipped_notes: 0,
        created_folders: 0,
    };
    let mut created_folder_set = BTreeSet::new();

    for entry in WalkDir::new(src_root).min_depth(1) {
        let entry = entry.map_err(|e| CoreError::Io(e.into()))?;
        let rel = entry
            .path()
            .strip_prefix(src_root)
            .map_err(|e| CoreError::InvalidPath(e.to_string()))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.starts_with('.') || rel_str == "manifest.json" {
            continue;
        }

        if entry.file_type().is_dir() {
            if let Ok(norm) = VaultStorage::normalize_folder_path(&rel_str)
                && !norm.is_empty()
            {
                let abs = storage.resolve_safe_path(&norm)?;
                if !abs.exists() {
                    fs::create_dir_all(abs)?;
                    created_folder_set.insert(norm);
                }
            }
            continue;
        }

        if rel_str.to_ascii_lowercase().ends_with(".md") {
            let content = fs::read_to_string(entry.path())?;
            import_single_markdown_file(
                storage,
                &rel_str,
                &content,
                policy,
                &mut summary,
                &mut created_folder_set,
            )?;
        }
    }

    summary.created_folders = created_folder_set.len();
    Ok(summary)
}

fn import_single_markdown_file(
    storage: &VaultStorage,
    rel_path: &str,
    content: &str,
    policy: ImportConflictPolicy,
    summary: &mut ImportSummary,
    created_folder_set: &mut BTreeSet<String>,
) -> Result<()> {
    let (folder_path, slug) = split_relative_path(rel_path)?;
    if !folder_path.is_empty() {
        let abs_dir = storage.resolve_safe_path(&folder_path)?;
        if !abs_dir.exists() {
            fs::create_dir_all(&abs_dir)?;
            created_folder_set.insert(folder_path.clone());
        }
    }

    let mut target_rel = VaultStorage::make_relative_path(&folder_path, &slug);
    let target_abs = storage.resolve_safe_path(&target_rel)?;

    if target_abs.exists() {
        match policy {
            ImportConflictPolicy::SkipExisting => {
                summary.skipped_notes += 1;
                return Ok(());
            }
            ImportConflictPolicy::Overwrite => {}
            ImportConflictPolicy::KeepBoth => {
                let unique_slug = storage.allocate_unique_slug(&folder_path, &slugify(&slug))?;
                target_rel = VaultStorage::make_relative_path(&folder_path, &unique_slug);
            }
        }
    }

    // Ensure imported content parses cleanly and gets canonical frontmatter if missing
    let (mut fm, body, had_fm) = parse_markdown_document(content, &slug)?;
    if policy == ImportConflictPolicy::KeepBoth && target_abs.exists() && had_fm {
        // Avoid duplicate UUIDs if keeping both copies
        fm.id = Uuid::new_v4();
    }
    let final_abs = storage.resolve_safe_path(&target_rel)?;
    let serialized = crate::frontmatter::serialize_markdown_document(&fm, &body)?;
    fs::write(final_abs, serialized)?;
    summary.imported_notes += 1;
    Ok(())
}

/// Helper to export directly to a ZIP file on disk.
pub fn export_vault_to_zip_file(
    storage: &VaultStorage,
    notes: &[Note],
    tombstones: &[Tombstone],
    dest_zip: impl AsRef<Path>,
) -> Result<()> {
    let bytes = export_vault_to_zip_bytes(storage, notes, tombstones)?;
    let mut f = File::create(dest_zip)?;
    f.write_all(&bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn roundtrip_zip_export_and_import() {
        let src_dir = tempdir().unwrap();
        let src_storage = VaultStorage::open(src_dir.path()).unwrap();
        src_storage.create_folder("work/q4").unwrap();
        src_storage.create_folder("empty-folder").unwrap();

        let now = Utc::now();
        let note = Note {
            id: Uuid::new_v4(),
            title: "Q4 Goals".to_string(),
            folder_path: "work/q4".to_string(),
            slug: "q4-goals".to_string(),
            relative_path: "work/q4/q4-goals.md".to_string(),
            tags: vec!["planning".to_string()],
            inline_tags: vec![],
            pinned: false,
            body: "Ship MVP.".to_string(),
            created_at: now,
            updated_at: now,
            content_hash: "h".to_string(),
            revision: 1,
        };
        src_storage.write_note_file(&note).unwrap();

        let zip_bytes =
            export_vault_to_zip_bytes(&src_storage, std::slice::from_ref(&note), &[]).unwrap();

        let dst_dir = tempdir().unwrap();
        let dst_storage = VaultStorage::open(dst_dir.path()).unwrap();
        let summary =
            import_zip_bytes_into_vault(&dst_storage, &zip_bytes, ImportConflictPolicy::KeepBoth)
                .unwrap();

        assert_eq!(summary.imported_notes, 1);
        assert!(dst_storage.list_folders().unwrap().contains(&"empty-folder".to_string()));
        let imported = dst_storage.scan_all_notes().unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].id, note.id);
        assert_eq!(imported[0].folder_path, "work/q4");
    }
}
