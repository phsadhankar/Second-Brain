use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use pulldown_cmark::{Options, Parser, html};
use regex::Regex;
use uuid::Uuid;

use crate::embeds::strip_fenced_code_blocks;
use crate::model::{LinkKind, LinkRef, normalize_tag};

fn wiki_link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[\[([^\]|\n]+?)(?:\|([^\]\n]+?))?\]\]").unwrap())
}

fn md_link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)(?:^|[^!@])\[([^\]]+)\]\(([^)\s]+)\)").unwrap())
}

fn inline_tag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Matches `#tag` or `#nested/tag` preceded by whitespace or start-of-line, starting with ASCII letter.
    RE.get_or_init(|| {
        Regex::new(r"(?:^|[\s(])#([a-zA-Z][a-zA-Z0-9_/-]{0,63})").unwrap()
    })
}

fn inline_code_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"`[^`\n]+`").unwrap())
}

fn explicit_embed_line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"@\[([^\]]*)\]\((https?://[^\s)]+)\)|!\[(embed|video|embed:[^\]]*)\]\((https?://[^\s)]+)\)"#).unwrap()
    })
}

/// Extracted raw link candidate before resolution against the vault index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLink {
    pub raw_target: String,
    pub alias: Option<String>,
    pub kind: LinkKind,
}

/// Strips both fenced code blocks and inline code spans for accurate link/tag extraction.
fn strip_code_regions(markdown: &str) -> String {
    let no_fence = strip_fenced_code_blocks(markdown);
    inline_code_regex().replace_all(&no_fence, " ").into_owned()
}

/// Extracts all outgoing note links (`[[Wiki Links]]` and relative `.md` Markdown links).
pub fn extract_links(markdown: &str) -> Vec<ParsedLink> {
    let cleaned = strip_code_regions(markdown);
    let mut links = Vec::new();

    for cap in wiki_link_regex().captures_iter(&cleaned) {
        let target = cap[1].trim().to_string();
        if target.is_empty() {
            continue;
        }
        let alias = cap.get(2).map(|m| m.as_str().trim().to_string());
        links.push(ParsedLink {
            raw_target: target,
            alias,
            kind: LinkKind::WikiLink,
        });
    }

    for cap in md_link_regex().captures_iter(&cleaned) {
        let label = cap[1].trim().to_string();
        let target = cap[2].trim();
        let lower = target.to_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mailto:")
            || target.starts_with('#')
        {
            continue;
        }
        if target.ends_with(".md") || !target.contains(':') {
            links.push(ParsedLink {
                raw_target: target.to_string(),
                alias: Some(label),
                kind: LinkKind::MarkdownNoteLink,
            });
        }
    }

    links
}

/// Extracts inline `#tags` from Markdown body, ignoring code blocks and headings.
pub fn extract_inline_tags(markdown: &str) -> Vec<String> {
    let cleaned = strip_code_regions(markdown);
    let mut tags = BTreeSet::new();
    for cap in inline_tag_regex().captures_iter(&cleaned) {
        let tag = normalize_tag(&cap[1]);
        if !tag.is_empty() {
            tags.insert(tag);
        }
    }
    tags.into_iter().collect()
}

/// Renders Markdown to sanitized HTML, resolving `[[Wiki Links]]` and marking explicit embeds.
pub fn render_markdown_to_safe_html(
    markdown: &str,
    resolved_links: &HashMap<String, LinkRef>,
) -> String {
    let preprocessed = preprocess_markdown_for_html(markdown, resolved_links);

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);

    let parser = Parser::new_ext(&preprocessed, options);
    let mut raw_html = String::new();
    html::push_html(&mut raw_html, parser);

    sanitize_html(&raw_html)
}

fn preprocess_markdown_for_html(
    markdown: &str,
    resolved_links: &HashMap<String, LinkRef>,
) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut in_fence = false;

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if in_fence {
            out.push_str(line);
            out.push('\n');
            continue;
        }

        // Replace explicit embeds `@[label](url)` / `![embed](url)` with a safe placeholder link
        let with_embeds = explicit_embed_line_regex().replace_all(line, |caps: &regex::Captures| {
            let (label, url) = if let Some(u) = caps.get(2) {
                let lbl = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
                (lbl, u.as_str())
            } else {
                let lbl = caps.get(3).map(|m| m.as_str().trim()).unwrap_or("Embed");
                let u = caps.get(4).map(|m| m.as_str()).unwrap_or("");
                (lbl, u)
            };
            let display = if label.is_empty() || label.eq_ignore_ascii_case("embed") {
                url
            } else {
                label
            };
            format!(
                r#"<a href="{}" class="embed-link" data-embed-url="{}" target="_blank" rel="noopener noreferrer">Embedded: {}</a>"#,
                html_escape_attr(url),
                html_escape_attr(url),
                html_escape_text(display)
            )
        });

        // Replace `[[target]]` or `[[target|alias]]` outside inline backticks
        let with_wiki = replace_wiki_links_outside_code(&with_embeds, resolved_links);
        out.push_str(&with_wiki);
        out.push('\n');
    }

    out
}

fn replace_wiki_links_outside_code(
    line: &str,
    resolved_links: &HashMap<String, LinkRef>,
) -> String {
    let mut result = String::with_capacity(line.len());
    let mut cursor = 0;

    for m in inline_code_regex().find_iter(line) {
        let segment = &line[cursor..m.start()];
        result.push_str(&replace_wiki_links_segment(segment, resolved_links));
        result.push_str(m.as_str());
        cursor = m.end();
    }
    result.push_str(&replace_wiki_links_segment(&line[cursor..], resolved_links));
    result
}

fn replace_wiki_links_segment(
    segment: &str,
    resolved_links: &HashMap<String, LinkRef>,
) -> String {
    wiki_link_regex()
        .replace_all(segment, |caps: &regex::Captures| {
            let target = caps[1].trim();
            let display = caps
                .get(2)
                .map(|m| m.as_str().trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(target);

            if let Some(link) = resolved_links.get(&target.to_lowercase())
                && let Some(note_id) = link.resolved_note_id
            {
                return format!(
                    r##"<a href="#note-{}" class="wiki-link resolved" data-note-id="{}" data-wiki-target="{}">{}</a>"##,
                    note_id,
                    note_id,
                    html_escape_attr(target),
                    html_escape_text(display)
                );
            }

            format!(
                r##"<a href="#create-{}" class="wiki-link unresolved" data-wiki-target="{}" title="Note not found yet: {}">{}</a>"##,
                html_escape_attr(target),
                html_escape_attr(target),
                html_escape_attr(target),
                html_escape_text(display)
            )
        })
        .into_owned()
}

fn sanitize_html(raw_html: &str) -> String {
    let mut builder = ammonia::Builder::default();
    builder.add_tags(&["input"]);
    builder.add_tag_attributes("a", &["class", "data-note-id", "data-wiki-target", "data-embed-url", "target", "title"]);
    builder.add_tag_attributes("input", &["type", "checked", "disabled"]);
    builder.link_rel(Some("noopener noreferrer"));
    builder.url_schemes(HashSet::from(["http", "https", "mailto"]));
    builder.clean(raw_html).to_string()
}

/// Builds a short readable snippet around a link target inside a note body.
pub fn extract_link_snippet(body: &str, target: &str) -> String {
    let lower_target = target.to_lowercase();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.to_lowercase().contains(&lower_target) {
            return truncate_chars(trimmed, 160);
        }
    }
    truncate_chars(body.trim(), 120)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn html_escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn html_escape_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Helper to index resolved links by lowercase raw target.
pub fn build_link_lookup(links: &[LinkRef]) -> HashMap<String, LinkRef> {
    let mut map = HashMap::new();
    for l in links {
        map.insert(l.raw_target.to_lowercase(), l.clone());
    }
    map
}

/// Extracts plain text preview for search indexing (strips Markdown syntax gently).
pub fn markdown_to_plain_text(markdown: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(markdown, options);
    let mut out = String::new();
    for event in parser {
        match event {
            pulldown_cmark::Event::Text(t) | pulldown_cmark::Event::Code(t) => {
                out.push_str(&t);
                out.push(' ');
            }
            pulldown_cmark::Event::SoftBreak | pulldown_cmark::Event::HardBreak => {
                out.push(' ');
            }
            _ => {}
        }
    }
    out
}

#[allow(dead_code)]
fn _unused_uuid_check(_: Uuid) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_wiki_links_md_links_and_tags_ignoring_code() {
        let md = r#"
# Title

See [[Project Plan|the plan]] and [Notes](sub/notes.md).
External [Site](https://example.com) is not an internal note link.
Tagged with #rust and #architecture/mvp.

```rust
let ignored = "[[NotALink]] #not_a_tag";
```
Inline `[[AlsoIgnored]] #ignored_inline`
"#;
        let links = extract_links(md);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].raw_target, "Project Plan");
        assert_eq!(links[0].alias.as_deref(), Some("the plan"));
        assert_eq!(links[0].kind, LinkKind::WikiLink);
        assert_eq!(links[1].raw_target, "sub/notes.md");
        assert_eq!(links[1].kind, LinkKind::MarkdownNoteLink);

        let tags = extract_inline_tags(md);
        assert_eq!(tags, vec!["architecture/mvp", "rust"]);
    }

    #[test]
    fn sanitizes_xss_and_renders_wiki_links() {
        let mut lookup = HashMap::new();
        let id = Uuid::new_v4();
        lookup.insert(
            "home".to_string(),
            LinkRef {
                raw_target: "Home".to_string(),
                alias: None,
                kind: LinkKind::WikiLink,
                resolved_note_id: Some(id),
                resolved_title: Some("Home".to_string()),
                resolved_path: Some("home.md".to_string()),
            },
        );
        let md = "Hello [[Home]] and [[Missing]] <script>alert(1)</script>";
        let html = render_markdown_to_safe_html(md, &lookup);
        assert!(!html.contains("<script>"));
        assert!(html.contains(&format!(r#"data-note-id="{id}""#)));
        assert!(html.contains(r#"class="wiki-link unresolved""#));
    }
}
