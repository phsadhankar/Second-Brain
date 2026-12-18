use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::Result;
use crate::model::normalize_tag;

fn is_false(v: &bool) -> bool {
    !*v
}

/// YAML frontmatter stored at the top of each `.md` note file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NoteFrontmatter {
    pub id: Uuid,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Parses a Markdown document into optional YAML frontmatter and body.
/// If frontmatter is absent, synthesizes metadata from the body/fallback title.
pub fn parse_markdown_document(
    raw: &str,
    fallback_title: &str,
) -> Result<(NoteFrontmatter, String, bool)> {
    let normalized = raw.replace("\r\n", "\n");
    if let Some((yaml_block, body)) = split_frontmatter(&normalized) {
        let mut fm: NoteFrontmatter = serde_yaml_ng::from_str(yaml_block)?;
        fm.tags = dedup_tags(&fm.tags);
        if fm.title.trim().is_empty() {
            fm.title = fallback_title.to_string();
        }
        return Ok((fm, body.to_string(), true));
    }

    let now = Utc::now();
    let derived_title = extract_h1_title(&normalized).unwrap_or_else(|| fallback_title.to_string());
    let fm = NoteFrontmatter {
        id: Uuid::new_v4(),
        title: derived_title,
        tags: Vec::new(),
        pinned: false,
        created_at: now,
        updated_at: now,
    };
    Ok((fm, normalized, false))
}

/// Serializes frontmatter and body into a portable `.md` file.
pub fn serialize_markdown_document(fm: &NoteFrontmatter, body: &str) -> Result<String> {
    let mut clean_fm = fm.clone();
    clean_fm.tags = dedup_tags(&clean_fm.tags);
    let yaml = serde_yaml_ng::to_string(&clean_fm)?;
    let yaml_trimmed = yaml.trim();
    let body_normalized = body.replace("\r\n", "\n");
    let body_trimmed = body_normalized.strip_prefix('\n').unwrap_or(&body_normalized);
    if body_trimmed.is_empty() {
        Ok(format!("---\n{yaml_trimmed}\n---\n"))
    } else {
        Ok(format!("---\n{yaml_trimmed}\n---\n{body_trimmed}"))
    }
}

fn split_frontmatter(input: &str) -> Option<(&str, &str)> {
    let rest = input.strip_prefix("---\n")?;
    if let Some(end_idx) = rest.find("\n---\n") {
        let yaml = &rest[..end_idx];
        let body = &rest[end_idx + "\n---\n".len()..];
        return Some((yaml, body));
    }
    if let Some(yaml) = rest.strip_suffix("\n---") {
        return Some((yaml, ""));
    }
    None
}

fn extract_h1_title(body: &str) -> Option<String> {
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("# ") {
            let clean = heading.trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

pub fn dedup_tags(tags: &[String]) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    for t in tags {
        let norm = normalize_tag(t);
        if !norm.is_empty() {
            seen.insert(norm);
        }
    }
    seen.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_frontmatter_and_body() {
        let now = DateTime::parse_from_rfc3339("2026-12-17T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let fm = NoteFrontmatter {
            id: Uuid::new_v4(),
            title: "Architecture Plan".to_string(),
            tags: vec!["#Rust".to_string(), "notes".to_string(), "rust".to_string()],
            pinned: true,
            created_at: now,
            updated_at: now,
        };
        let body = "# Heading\n\nHello [[World]]\n";
        let serialized = serialize_markdown_document(&fm, body).unwrap();
        let (parsed_fm, parsed_body, had_fm) =
            parse_markdown_document(&serialized, "fallback").unwrap();

        assert!(had_fm);
        assert_eq!(parsed_fm.id, fm.id);
        assert_eq!(parsed_fm.title, "Architecture Plan");
        assert_eq!(parsed_fm.tags, vec!["notes", "rust"]);
        assert!(parsed_fm.pinned);
        assert_eq!(parsed_body, body);
    }

    #[test]
    fn plain_markdown_derives_h1_title() {
        let raw = "# Imported Note\n\nSome content.";
        let (fm, body, had_fm) = parse_markdown_document(raw, "fallback").unwrap();
        assert!(!had_fm);
        assert_eq!(fm.title, "Imported Note");
        assert_eq!(body, raw);
    }
}
