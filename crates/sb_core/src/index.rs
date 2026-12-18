use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::error::Result;
use crate::markdown::{extract_link_snippet, extract_links, markdown_to_plain_text};
use crate::model::{
    BacklinkInfo, GraphEdge, GraphNode, KnowledgeGraph, LinkKind, LinkRef, Note, NoteSummary,
    SearchHit, SearchQuery, TagCount, Tombstone, normalize_tag,
};

/// SQLite + FTS5 index managing full-text search, tags, backlinks, and sync tombstones.
pub struct VaultIndex {
    conn: Connection,
}

impl VaultIndex {
    /// Opens (or creates) the SQLite index database and runs idempotent migrations.
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS notes (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                slug TEXT NOT NULL,
                relative_path TEXT NOT NULL UNIQUE,
                tags_json TEXT NOT NULL,
                all_tags_json TEXT NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                body TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                revision INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS note_tags (
                note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
                tag TEXT NOT NULL,
                PRIMARY KEY (note_id, tag)
            );

            CREATE TABLE IF NOT EXISTS links (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source_note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
                raw_target TEXT NOT NULL,
                alias TEXT,
                link_kind TEXT NOT NULL,
                target_note_id TEXT,
                snippet TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_links_target ON links(target_note_id);
            CREATE INDEX IF NOT EXISTS idx_links_source ON links(source_note_id);
            CREATE INDEX IF NOT EXISTS idx_note_tags_tag ON note_tags(tag);
            CREATE INDEX IF NOT EXISTS idx_notes_folder ON notes(folder_path);

            CREATE VIRTUAL TABLE IF NOT EXISTS notes_fts USING fts5(
                note_id UNINDEXED,
                title,
                body,
                tags_text,
                folder_path,
                tokenize = 'unicode61'
            );

            CREATE TABLE IF NOT EXISTS tombstones (
                note_id TEXT PRIMARY KEY,
                deleted_at TEXT NOT NULL,
                last_path TEXT NOT NULL
            );
            "#,
        )?;
        ensure_pinned_column(&conn)?;
        Ok(Self { conn })
    }

    /// Rebuilds the entire index from the canonical list of notes on disk.
    pub fn rebuild_from_notes(&mut self, notes: &[Note]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM links", [])?;
        tx.execute("DELETE FROM note_tags", [])?;
        tx.execute("DELETE FROM notes_fts", [])?;
        tx.execute("DELETE FROM notes", [])?;

        for note in notes {
            upsert_note_row(&tx, note)?;
        }
        recompute_all_links(&tx, notes)?;
        tx.commit()?;
        Ok(())
    }

    /// Upserts a single note and refreshes link resolution across the vault.
    pub fn upsert_note(&mut self, note: &Note) -> Result<i64> {
        let tx = self.conn.transaction()?;
        let existing_rev: Option<i64> = tx
            .query_row(
                "SELECT revision FROM notes WHERE id = ?1",
                params![note.id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let next_rev = existing_rev.map(|r| r + 1).unwrap_or(note.revision.max(1));

        let mut updated = note.clone();
        updated.revision = next_rev;
        upsert_note_row(&tx, &updated)?;

        // Remove any prior tombstone if this note ID was re-imported/restored
        tx.execute(
            "DELETE FROM tombstones WHERE note_id = ?1",
            params![note.id.to_string()],
        )?;

        let all_notes = load_all_note_metas(&tx)?;
        recompute_links_for_note(&tx, &updated, &all_notes)?;
        resolve_pending_targets(&tx, &all_notes)?;
        tx.commit()?;
        Ok(next_rev)
    }

    /// Removes a note from the index and writes a sync tombstone.
    pub fn delete_note(&mut self, note_id: Uuid, last_path: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        let id_str = note_id.to_string();
        tx.execute("DELETE FROM notes_fts WHERE note_id = ?1", params![&id_str])?;
        tx.execute("DELETE FROM notes WHERE id = ?1", params![&id_str])?;
        tx.execute(
            "UPDATE links SET target_note_id = NULL WHERE target_note_id = ?1",
            params![&id_str],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO tombstones (note_id, deleted_at, last_path) VALUES (?1, ?2, ?3)",
            params![&id_str, Utc::now().to_rfc3339(), last_path],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Returns all note summaries ordered by pinned status, then updated timestamp descending.
    pub fn list_notes(&self, folder_filter: Option<&str>, tag_filter: Option<&str>) -> Result<Vec<NoteSummary>> {
        let mut sql = String::from(
            "SELECT DISTINCT n.id, n.title, n.folder_path, n.slug, n.relative_path, n.all_tags_json, n.pinned, n.updated_at, n.revision
             FROM notes n ",
        );
        let mut conditions = Vec::new();
        let mut bound: Vec<String> = Vec::new();

        if let Some(tag) = tag_filter {
            let norm = normalize_tag(tag);
            if !norm.is_empty() {
                sql.push_str("JOIN note_tags nt ON nt.note_id = n.id ");
                conditions.push("nt.tag = ?".to_string());
                bound.push(norm);
            }
        }
        if let Some(folder) = folder_filter {
            let clean = folder.trim_matches('/');
            if !clean.is_empty() {
                conditions.push("(n.folder_path = ? OR n.folder_path LIKE ?)".to_string());
                bound.push(clean.to_string());
                bound.push(format!("{clean}/%"));
            }
        }
        if !conditions.is_empty() {
            sql.push_str("WHERE ");
            sql.push_str(&conditions.join(" AND "));
            sql.push(' ');
        }
        sql.push_str("ORDER BY n.pinned DESC, n.updated_at DESC, n.title ASC");

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bound.iter()), |row| {
            let id_str: String = row.get(0)?;
            let tags_json: String = row.get(5)?;
            let pinned_int: i64 = row.get(6)?;
            let updated_str: String = row.get(7)?;
            Ok((
                id_str,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                tags_json,
                pinned_int != 0,
                updated_str,
                row.get::<_, i64>(8)?,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (
                id_str,
                title,
                folder_path,
                slug,
                relative_path,
                tags_json,
                pinned,
                updated_str,
                revision,
            ) = row?;
            let id = Uuid::parse_str(&id_str).unwrap_or_else(|_| Uuid::nil());
            let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
            let updated_at = DateTime::parse_from_rfc3339(&updated_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(NoteSummary {
                id,
                title,
                folder_path,
                slug,
                relative_path,
                tags,
                pinned,
                updated_at,
                revision,
            });
        }
        Ok(out)
    }

    /// Looks up a note's relative path by its UUID.
    pub fn get_note_path_by_id(&self, id: Uuid) -> Result<Option<String>> {
        let path = self
            .conn
            .query_row(
                "SELECT relative_path FROM notes WHERE id = ?1",
                params![id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(path)
    }

    /// Returns current revision for a note ID if indexed.
    pub fn get_revision(&self, id: Uuid) -> Result<i64> {
        let rev = self
            .conn
            .query_row(
                "SELECT revision FROM notes WHERE id = ?1",
                params![id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(rev.unwrap_or(1))
    }

    /// Returns all unique tags with counts.
    pub fn list_tags(&self) -> Result<Vec<TagCount>> {
        let mut stmt = self.conn.prepare(
            "SELECT tag, COUNT(*) as cnt FROM note_tags GROUP BY tag ORDER BY cnt DESC, tag ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(TagCount {
                tag: row.get(0)?,
                count: row.get::<_, i64>(1)? as usize,
            })
        })?;
        let mut tags = Vec::new();
        for row in rows {
            tags.push(row?);
        }
        Ok(tags)
    }

    /// Returns outgoing links for a given note ID (with resolution metadata).
    pub fn get_outgoing_links(&self, note_id: Uuid) -> Result<Vec<LinkRef>> {
        let mut stmt = self.conn.prepare(
            "SELECT l.raw_target, l.alias, l.link_kind, l.target_note_id, n.title, n.relative_path
             FROM links l
             LEFT JOIN notes n ON n.id = l.target_note_id
             WHERE l.source_note_id = ?1
             ORDER BY l.id ASC",
        )?;
        let rows = stmt.query_map(params![note_id.to_string()], |row| {
            let kind_str: String = row.get(2)?;
            let target_id_str: Option<String> = row.get(3)?;
            Ok(LinkRef {
                raw_target: row.get(0)?,
                alias: row.get(1)?,
                kind: match kind_str.as_str() {
                    "markdown_note_link" => LinkKind::MarkdownNoteLink,
                    _ => LinkKind::WikiLink,
                },
                resolved_note_id: target_id_str.and_then(|s| Uuid::parse_str(&s).ok()),
                resolved_title: row.get(4)?,
                resolved_path: row.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Resolves outgoing links for an unsaved draft Markdown body without mutating the index.
    pub fn resolve_links_for_draft(&self, source_folder: &str, body: &str) -> Result<Vec<LinkRef>> {
        let metas = load_all_note_metas_conn(&self.conn)?;
        let parsed = extract_links(body);
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for pl in parsed {
            let key = format!("{:?}:{}", pl.kind, pl.raw_target.to_lowercase());
            if !seen.insert(key) {
                continue;
            }
            let target_id = resolve_target_id(&pl.raw_target, source_folder, &metas);
            let meta = target_id.and_then(|id| metas.iter().find(|m| m.id == id));
            out.push(LinkRef {
                raw_target: pl.raw_target,
                alias: pl.alias,
                kind: pl.kind,
                resolved_note_id: target_id,
                resolved_title: meta.map(|m| m.title.clone()),
                resolved_path: meta.map(|m| m.relative_path.clone()),
            });
        }
        Ok(out)
    }

    /// Returns incoming backlinks pointing to `note_id`.
    pub fn get_backlinks(&self, note_id: Uuid) -> Result<Vec<BacklinkInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT n.id, n.title, n.relative_path, n.folder_path, l.raw_target, l.snippet
             FROM links l
             JOIN notes n ON n.id = l.source_note_id
             WHERE l.target_note_id = ?1 AND l.source_note_id != ?1
             ORDER BY n.updated_at DESC, n.title ASC",
        )?;
        let rows = stmt.query_map(params![note_id.to_string()], |row| {
            let id_str: String = row.get(0)?;
            Ok(BacklinkInfo {
                source_id: Uuid::parse_str(&id_str).unwrap_or_else(|_| Uuid::nil()),
                source_title: row.get(1)?,
                source_path: row.get(2)?,
                source_folder: row.get(3)?,
                raw_target: row.get(4)?,
                snippet: row.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Executes full-text search across title, contents, tags, and folder names.
    pub fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>> {
        let limit = if query.limit == 0 { 50 } else { query.limit.min(200) };
        let trimmed_q = query.query.trim();

        // Empty query falls back to filtered recents
        if trimmed_q.is_empty() {
            let summaries = self.list_notes(query.folder.as_deref(), query.tag.as_deref())?;
            return Ok(summaries
                .into_iter()
                .take(limit)
                .map(|s| SearchHit {
                    id: s.id,
                    title: s.title,
                    folder_path: s.folder_path,
                    relative_path: s.relative_path,
                    tags: s.tags,
                    snippet: String::new(),
                    rank: 0.0,
                    updated_at: s.updated_at,
                })
                .collect());
        }

        let Some(fts_expr) = build_fts_query(trimmed_q) else {
            return Ok(Vec::new());
        };

        let mut sql = String::from(
            "SELECT n.id, n.title, n.folder_path, n.relative_path, n.all_tags_json,
                    snippet(notes_fts, 2, '', '', '…', 20) as snip,
                    bm25(notes_fts, 10.0, 2.0, 6.0, 4.0) as score,
                    n.updated_at
             FROM notes_fts
             JOIN notes n ON n.id = notes_fts.note_id ",
        );

        let mut conditions = vec!["notes_fts MATCH ?".to_string()];
        let mut bound: Vec<String> = vec![fts_expr];

        if let Some(tag) = &query.tag {
            let norm = normalize_tag(tag);
            if !norm.is_empty() {
                sql.push_str("JOIN note_tags nt ON nt.note_id = n.id ");
                conditions.push("nt.tag = ?".to_string());
                bound.push(norm);
            }
        }
        if let Some(folder) = &query.folder {
            let clean = folder.trim_matches('/');
            if !clean.is_empty() {
                conditions.push("(n.folder_path = ? OR n.folder_path LIKE ?)".to_string());
                bound.push(clean.to_string());
                bound.push(format!("{clean}/%"));
            }
        }

        sql.push_str("WHERE ");
        sql.push_str(&conditions.join(" AND "));
        sql.push_str(&format!(" ORDER BY score ASC, n.updated_at DESC LIMIT {limit}"));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bound.iter()), |row| {
            let id_str: String = row.get(0)?;
            let tags_json: String = row.get(4)?;
            let updated_str: String = row.get(7)?;
            Ok((
                id_str,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                tags_json,
                row.get::<_, String>(5)?,
                row.get::<_, f64>(6)?,
                updated_str,
            ))
        })?;

        let mut hits = Vec::new();
        for row in rows {
            let (id_str, title, folder_path, relative_path, tags_json, snippet, rank, updated_str) = row?;
            hits.push(SearchHit {
                id: Uuid::parse_str(&id_str).unwrap_or_else(|_| Uuid::nil()),
                title,
                folder_path,
                relative_path,
                tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                snippet: snippet.trim().to_string(),
                rank,
                updated_at: DateTime::parse_from_rfc3339(&updated_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            });
        }
        Ok(hits)
    }

    /// Returns recorded deletion tombstones for future sync adapters.
    pub fn list_tombstones(&self) -> Result<Vec<Tombstone>> {
        let mut stmt = self
            .conn
            .prepare("SELECT note_id, deleted_at, last_path FROM tombstones ORDER BY deleted_at DESC")?;
        let rows = stmt.query_map([], |row| {
            let id_str: String = row.get(0)?;
            let dt_str: String = row.get(1)?;
            Ok(Tombstone {
                note_id: Uuid::parse_str(&id_str).unwrap_or_else(|_| Uuid::nil()),
                deleted_at: DateTime::parse_from_rfc3339(&dt_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                last_path: row.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Builds a directed knowledge graph of notes and resolved links, optionally filtered by folder/tag.
    pub fn build_knowledge_graph(
        &self,
        folder_filter: Option<&str>,
        tag_filter: Option<&str>,
    ) -> Result<KnowledgeGraph> {
        let notes = self.list_notes(folder_filter, tag_filter)?;
        let included_ids: std::collections::HashSet<Uuid> = notes.iter().map(|n| n.id).collect();

        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT source_note_id, target_note_id
             FROM links
             WHERE target_note_id IS NOT NULL AND source_note_id != target_note_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;

        let mut edges = Vec::new();
        let mut outgoing_counts: HashMap<Uuid, usize> = HashMap::new();
        let mut backlink_counts: HashMap<Uuid, usize> = HashMap::new();

        for row in rows {
            let (src_str, dst_str) = row?;
            if let (Ok(source), Ok(target)) = (Uuid::parse_str(&src_str), Uuid::parse_str(&dst_str))
                && included_ids.contains(&source)
                && included_ids.contains(&target)
            {
                *outgoing_counts.entry(source).or_insert(0) += 1;
                *backlink_counts.entry(target).or_insert(0) += 1;
                edges.push(GraphEdge { source, target });
            }
        }

        let nodes = notes
            .into_iter()
            .map(|n| GraphNode {
                backlink_count: *backlink_counts.get(&n.id).unwrap_or(&0),
                outgoing_count: *outgoing_counts.get(&n.id).unwrap_or(&0),
                id: n.id,
                title: n.title,
                folder_path: n.folder_path,
                tags: n.tags,
                pinned: n.pinned,
            })
            .collect();

        Ok(KnowledgeGraph { nodes, edges })
    }
}

fn ensure_pinned_column(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("PRAGMA table_info(notes)")?;
    let cols: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if !cols.iter().any(|c| c == "pinned") {
        conn.execute(
            "ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

#[derive(Clone)]
struct NoteMeta {
    id: Uuid,
    title: String,
    folder_path: String,
    slug: String,
    relative_path: String,
}

fn upsert_note_row(tx: &rusqlite::Transaction<'_>, note: &Note) -> Result<()> {
    let id_str = note.id.to_string();
    let all_tags = note.all_tags();
    let tags_json = serde_json::to_string(&note.tags)?;
    let all_tags_json = serde_json::to_string(&all_tags)?;

    tx.execute(
        "INSERT INTO notes (id, title, folder_path, slug, relative_path, tags_json, all_tags_json, pinned, body, created_at, updated_at, content_hash, revision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            folder_path = excluded.folder_path,
            slug = excluded.slug,
            relative_path = excluded.relative_path,
            tags_json = excluded.tags_json,
            all_tags_json = excluded.all_tags_json,
            pinned = excluded.pinned,
            body = excluded.body,
            created_at = excluded.created_at,
            updated_at = excluded.updated_at,
            content_hash = excluded.content_hash,
            revision = excluded.revision",
        params![
            &id_str,
            &note.title,
            &note.folder_path,
            &note.slug,
            &note.relative_path,
            tags_json,
            all_tags_json,
            i64::from(note.pinned),
            &note.body,
            note.created_at.to_rfc3339(),
            note.updated_at.to_rfc3339(),
            &note.content_hash,
            note.revision,
        ],
    )?;

    tx.execute("DELETE FROM note_tags WHERE note_id = ?1", params![&id_str])?;
    for tag in &all_tags {
        tx.execute(
            "INSERT OR IGNORE INTO note_tags (note_id, tag) VALUES (?1, ?2)",
            params![&id_str, tag],
        )?;
    }

    tx.execute("DELETE FROM notes_fts WHERE note_id = ?1", params![&id_str])?;
    let plain_body = markdown_to_plain_text(&note.body);
    let tags_text = all_tags.join(" ");
    let folder_tokens = note.folder_path.replace('/', " ");
    tx.execute(
        "INSERT INTO notes_fts (note_id, title, body, tags_text, folder_path) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![&id_str, &note.title, plain_body, tags_text, folder_tokens],
    )?;
    Ok(())
}

fn load_all_note_metas(tx: &rusqlite::Transaction<'_>) -> Result<Vec<NoteMeta>> {
    load_all_note_metas_conn(tx)
}

fn load_all_note_metas_conn(conn: &Connection) -> Result<Vec<NoteMeta>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, folder_path, slug, relative_path FROM notes ORDER BY relative_path ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        let id_str: String = row.get(0)?;
        Ok(NoteMeta {
            id: Uuid::parse_str(&id_str).unwrap_or_else(|_| Uuid::nil()),
            title: row.get(1)?,
            folder_path: row.get(2)?,
            slug: row.get(3)?,
            relative_path: row.get(4)?,
        })
    })?;
    let mut metas = Vec::new();
    for r in rows {
        metas.push(r?);
    }
    Ok(metas)
}

fn recompute_all_links(tx: &rusqlite::Transaction<'_>, notes: &[Note]) -> Result<()> {
    let metas: Vec<NoteMeta> = notes
        .iter()
        .map(|n| NoteMeta {
            id: n.id,
            title: n.title.clone(),
            folder_path: n.folder_path.clone(),
            slug: n.slug.clone(),
            relative_path: n.relative_path.clone(),
        })
        .collect();
    for note in notes {
        recompute_links_for_note(tx, note, &metas)?;
    }
    Ok(())
}

fn recompute_links_for_note(
    tx: &rusqlite::Transaction<'_>,
    note: &Note,
    metas: &[NoteMeta],
) -> Result<()> {
    let id_str = note.id.to_string();
    tx.execute("DELETE FROM links WHERE source_note_id = ?1", params![&id_str])?;
    let parsed_links = extract_links(&note.body);
    let mut seen = std::collections::HashSet::new();

    for pl in parsed_links {
        let key = format!("{:?}:{}", pl.kind, pl.raw_target.to_lowercase());
        if !seen.insert(key) {
            continue;
        }
        let resolved_id = resolve_target_id(&pl.raw_target, &note.folder_path, metas);
        let snippet = extract_link_snippet(&note.body, &pl.raw_target);
        let kind_str = match pl.kind {
            LinkKind::WikiLink => "wiki_link",
            LinkKind::MarkdownNoteLink => "markdown_note_link",
        };
        tx.execute(
            "INSERT INTO links (source_note_id, raw_target, alias, link_kind, target_note_id, snippet)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                &id_str,
                &pl.raw_target,
                &pl.alias,
                kind_str,
                resolved_id.map(|u| u.to_string()),
                snippet,
            ],
        )?;
    }
    Ok(())
}

fn resolve_pending_targets(tx: &rusqlite::Transaction<'_>, metas: &[NoteMeta]) -> Result<()> {
    let mut stmt = tx.prepare(
        "SELECT l.id, l.raw_target, n.folder_path
         FROM links l
         JOIN notes n ON n.id = l.source_note_id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut updates = Vec::new();
    for r in rows {
        let (link_row_id, raw_target, source_folder) = r?;
        let target_id = resolve_target_id(&raw_target, &source_folder, metas);
        updates.push((link_row_id, target_id.map(|u| u.to_string())));
    }
    drop(stmt);

    for (link_row_id, target_id) in updates {
        tx.execute(
            "UPDATE links SET target_note_id = ?1 WHERE id = ?2",
            params![target_id, link_row_id],
        )?;
    }
    Ok(())
}

fn resolve_target_id(raw_target: &str, source_folder: &str, metas: &[NoteMeta]) -> Option<Uuid> {
    let trimmed = raw_target.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Direct UUID match
    if let Ok(uuid) = Uuid::parse_str(trimmed)
        && let Some(m) = metas.iter().find(|m| m.id == uuid)
    {
        return Some(m.id);
    }

    // 2. Relative path match (resolved from source_folder or vault root)
    let normalized_rel = resolve_relative_note_path(source_folder, trimmed);
    let with_md = if normalized_rel.ends_with(".md") {
        normalized_rel.clone()
    } else {
        format!("{normalized_rel}.md")
    };
    if let Some(m) = metas
        .iter()
        .find(|m| m.relative_path.eq_ignore_ascii_case(&with_md))
    {
        return Some(m.id);
    }

    let root_rel = trimmed.trim_start_matches('/').to_string();
    let root_with_md = if root_rel.ends_with(".md") {
        root_rel
    } else {
        format!("{root_rel}.md")
    };
    if let Some(m) = metas
        .iter()
        .find(|m| m.relative_path.eq_ignore_ascii_case(&root_with_md))
    {
        return Some(m.id);
    }

    // 3. Title match (prefer same folder first)
    let lower = trimmed.trim_end_matches(".md").to_lowercase();
    if let Some(m) = metas
        .iter()
        .find(|m| m.folder_path == source_folder && m.title.to_lowercase() == lower)
    {
        return Some(m.id);
    }
    if let Some(m) = metas.iter().find(|m| m.title.to_lowercase() == lower) {
        return Some(m.id);
    }

    // 4. Slug match
    if let Some(m) = metas
        .iter()
        .find(|m| m.folder_path == source_folder && m.slug.to_lowercase() == lower)
    {
        return Some(m.id);
    }
    if let Some(m) = metas.iter().find(|m| m.slug.to_lowercase() == lower) {
        return Some(m.id);
    }

    None
}

fn resolve_relative_note_path(source_folder: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') || source_folder.is_empty() {
        Vec::new()
    } else {
        source_folder.split('/').filter(|s| !s.is_empty()).collect()
    };
    let normalized_target = target.replace('\\', "/");
    for seg in normalized_target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn build_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .filter_map(|word| {
            let cleaned: String = word
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == '/')
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                // Quote literal and add prefix wildcard for responsive as-you-type search
                Some(format!("\"{cleaned}\"*"))
            }
        })
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" AND "))
    }
}

/// Builds a hierarchical `FolderNode` tree from disk folders and indexed note counts.
pub fn build_folder_tree(disk_folders: &[String], notes: &[NoteSummary]) -> crate::model::FolderNode {
    use crate::model::FolderNode;
    let mut counts: HashMap<String, usize> = HashMap::new();
    for note in notes {
        *counts.entry(note.folder_path.clone()).or_insert(0) += 1;
    }

    let mut all_paths: std::collections::BTreeSet<String> = disk_folders.iter().cloned().collect();
    for note in notes {
        if !note.folder_path.is_empty() {
            // Ensure ancestor folders exist in the tree
            let mut acc = String::new();
            for part in note.folder_path.split('/') {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                all_paths.insert(acc.clone());
            }
        }
    }

    let mut root = FolderNode {
        name: "Vault".to_string(),
        path: String::new(),
        note_count: *counts.get("").unwrap_or(&0),
        children: Vec::new(),
    };

    for path in all_paths {
        insert_folder_path(&mut root, &path, *counts.get(&path).unwrap_or(&0));
    }
    root
}

fn insert_folder_path(root: &mut crate::model::FolderNode, full_path: &str, note_count: usize) {
    let parts: Vec<&str> = full_path.split('/').filter(|s| !s.is_empty()).collect();
    let mut current = root;
    let mut acc = String::new();
    for (idx, part) in parts.iter().enumerate() {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(part);
        let pos = current.children.iter().position(|c| c.name == *part);
        let child_idx = match pos {
            Some(i) => i,
            None => {
                current.children.push(crate::model::FolderNode {
                    name: (*part).to_string(),
                    path: acc.clone(),
                    note_count: 0,
                    children: Vec::new(),
                });
                current.children.len() - 1
            }
        };
        current = &mut current.children[child_idx];
        if idx + 1 == parts.len() {
            current.note_count = note_count;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn sample_note(title: &str, folder: &str, body: &str, tags: Vec<&str>) -> Note {
        let now = Utc::now();
        let slug = crate::storage::slugify(title);
        let rel = crate::storage::VaultStorage::make_relative_path(folder, &slug);
        Note {
            id: Uuid::new_v4(),
            title: title.to_string(),
            folder_path: folder.to_string(),
            slug,
            relative_path: rel,
            tags: tags.into_iter().map(String::from).collect(),
            inline_tags: crate::markdown::extract_inline_tags(body),
            pinned: false,
            body: body.to_string(),
            created_at: now,
            updated_at: now,
            content_hash: "h".to_string(),
            revision: 1,
        }
    }

    #[test]
    fn fts_searches_content_title_tags_and_folder() {
        let dir = tempdir().unwrap();
        let mut idx = VaultIndex::open(dir.path().join("index.db")).unwrap();

        let n1 = sample_note(
            "Rust Async Guide",
            "engineering/backend",
            "Tokio channels and cancellation tokens.",
            vec!["systems"],
        );
        let n2 = sample_note(
            "Grocery List",
            "personal",
            "Apples, coffee, oats #errands",
            vec![],
        );
        idx.rebuild_from_notes(&[n1.clone(), n2.clone()]).unwrap();

        // Match title
        let hits = idx
            .search(&SearchQuery {
                query: "Async".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, n1.id);

        // Match body
        let hits = idx
            .search(&SearchQuery {
                query: "cancellation".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hits.len(), 1);

        // Match tag
        let hits = idx
            .search(&SearchQuery {
                query: "errands".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, n2.id);

        // Match folder name
        let hits = idx
            .search(&SearchQuery {
                query: "backend".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, n1.id);
    }

    #[test]
    fn resolves_backlinks_across_notes() {
        let dir = tempdir().unwrap();
        let mut idx = VaultIndex::open(dir.path().join("index.db")).unwrap();

        let target = sample_note("Architecture", "docs", "Core architecture overview.", vec![]);
        let source = sample_note(
            "Meeting Notes",
            "work",
            "Reviewed [[Architecture]] decisions today.",
            vec![],
        );
        idx.rebuild_from_notes(&[target.clone(), source.clone()])
            .unwrap();

        let backlinks = idx.get_backlinks(target.id).unwrap();
        assert_eq!(backlinks.len(), 1);
        assert_eq!(backlinks[0].source_id, source.id);
        assert!(backlinks[0].snippet.contains("[[Architecture]]"));
    }
}
