use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;
use url::Url;

use crate::model::{EmbedDescriptor, EmbedKind};

fn explicit_embed_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?m)(?:!\[([^\]]*)\]|@\[([^\]]*)\])\((https?://[^\s)]+)\)"#).unwrap()
    })
}

fn markdown_link_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?m)\[([^\]]+)\]\((https?://[^\s)]+)\)"#).unwrap())
}

fn bare_url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"https?://[^\s<>\[\]()"'`]+"#).unwrap())
}

/// Extracts and classifies remote web/video/schedule embed candidates from Markdown.
/// Note: Image URLs without explicit `@[embed]` or video extensions are left as normal Markdown
/// unless explicitly marked `@[embed](...)` or `![embed](...)` / `![video](...)`.
pub fn extract_embeds(markdown: &str) -> Vec<EmbedDescriptor> {
    let cleaned = strip_fenced_code_blocks(markdown);
    let mut seen_urls = HashSet::new();
    let mut ordered: Vec<(usize, EmbedDescriptor)> = Vec::new();

    // 1. Explicit embeds: `![embed](url)`, `![video](url)`, `@[embed](url)`, `@[title](url)`
    for cap in explicit_embed_regex().captures_iter(&cleaned) {
        let start = cap.get(0).map(|m| m.start()).unwrap_or(0);
        let label = cap
            .get(1)
            .or_else(|| cap.get(2))
            .map(|m| m.as_str().trim())
            .unwrap_or("");
        let raw_url = cap.get(3).map(|m| m.as_str()).unwrap_or("");
        let is_image_syntax = cap.get(1).is_some();
        let lower_label = label.to_lowercase();
        let is_video_or_embed_label =
            lower_label == "embed" || lower_label == "video" || lower_label.starts_with("embed:");

        let classified = classify_url(raw_url, non_empty(label), true);
        if let Some(desc) = classified {
            // If user wrote `![alt](https://example.com/photo.png)`, treat as image unless it's
            // a video or explicitly labeled embed/video.
            if is_image_syntax && !is_video_or_embed_label && is_probable_image_url(raw_url) {
                continue;
            }
            if seen_urls.insert(desc.url.clone()) {
                ordered.push((start, desc));
            }
        }
    }

    // 2. Standard Markdown links `[Title](https://...)`
    for cap in markdown_link_regex().captures_iter(&cleaned) {
        let start = cap.get(0).map(|m| m.start()).unwrap_or(0);
        let label = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let raw_url = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        if let Some(desc) = classify_url(raw_url, non_empty(label), false)
            && seen_urls.insert(desc.url.clone())
        {
            ordered.push((start, desc));
        }
    }

    // 3. Bare URLs
    for m in bare_url_regex().find_iter(&cleaned) {
        let raw_url = trim_trailing_punctuation(m.as_str());
        if let Some(desc) = classify_url(raw_url, None, false)
            && seen_urls.insert(desc.url.clone())
        {
            ordered.push((m.start(), desc));
        }
    }

    ordered.sort_by_key(|(pos, _)| *pos);
    ordered.into_iter().map(|(_, desc)| desc).collect()
}

/// Classifies a single `http`/`https` URL into a structured embed descriptor.
pub fn classify_url(
    raw_url: &str,
    label: Option<String>,
    is_explicit_embed: bool,
) -> Option<EmbedDescriptor> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }

    let host = parsed.host_str()?.to_lowercase();
    let canonical_url = parsed.to_string();

    if let Some(yt_id) = extract_youtube_id(&parsed, &host) {
        return Some(EmbedDescriptor {
            url: canonical_url,
            kind: EmbedKind::YouTube,
            provider: "YouTube".to_string(),
            title: label,
            embed_url: Some(format!("https://www.youtube-nocookie.com/embed/{yt_id}")),
            is_explicit_embed,
        });
    }

    if let Some(vimeo_id) = extract_vimeo_id(&parsed, &host) {
        return Some(EmbedDescriptor {
            url: canonical_url,
            kind: EmbedKind::Vimeo,
            provider: "Vimeo".to_string(),
            title: label,
            embed_url: Some(format!("https://player.vimeo.com/video/{vimeo_id}")),
            is_explicit_embed,
        });
    }

    if is_direct_video_path(parsed.path()) {
        return Some(EmbedDescriptor {
            url: canonical_url.clone(),
            kind: EmbedKind::DirectVideo,
            provider: host,
            title: label,
            embed_url: Some(canonical_url),
            is_explicit_embed,
        });
    }

    if is_schedule_or_calendar_hint(&parsed, &host, label.as_deref()) {
        return Some(EmbedDescriptor {
            url: canonical_url.clone(),
            kind: EmbedKind::ScheduleOrCalendar,
            provider: host,
            title: label,
            embed_url: if is_explicit_embed {
                Some(canonical_url)
            } else {
                None
            },
            is_explicit_embed,
        });
    }

    Some(EmbedDescriptor {
        url: canonical_url.clone(),
        kind: EmbedKind::WebPage,
        provider: host,
        title: label,
        embed_url: if is_explicit_embed {
            Some(canonical_url)
        } else {
            None
        },
        is_explicit_embed,
    })
}

fn extract_youtube_id(url: &Url, host: &str) -> Option<String> {
    let clean_host = host.strip_prefix("www.").unwrap_or(host);
    if clean_host == "youtu.be" {
        let seg = url.path_segments()?.next()?;
        return validate_video_id(seg);
    }
    if clean_host == "youtube.com" || clean_host == "m.youtube.com" || clean_host == "youtube-nocookie.com" {
        let path = url.path();
        if path == "/watch" {
            for (k, v) in url.query_pairs() {
                if k == "v" {
                    return validate_video_id(&v);
                }
            }
        }
        if let Some(rest) = path.strip_prefix("/embed/") {
            let seg = rest.split('/').next()?;
            return validate_video_id(seg);
        }
        if let Some(rest) = path.strip_prefix("/shorts/") {
            let seg = rest.split('/').next()?;
            return validate_video_id(seg);
        }
    }
    None
}

fn extract_vimeo_id(url: &Url, host: &str) -> Option<String> {
    let clean_host = host.strip_prefix("www.").unwrap_or(host);
    if clean_host == "vimeo.com" {
        let seg = url.path_segments()?.next()?;
        if !seg.is_empty() && seg.chars().all(|c| c.is_ascii_digit()) {
            return Some(seg.to_string());
        }
    }
    if clean_host == "player.vimeo.com"
        && let Some(rest) = url.path().strip_prefix("/video/")
    {
        let seg = rest.split('/').next()?;
        if !seg.is_empty() && seg.chars().all(|c| c.is_ascii_digit()) {
            return Some(seg.to_string());
        }
    }
    None
}

fn validate_video_id(id: &str) -> Option<String> {
    if !id.is_empty()
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Some(id.to_string())
    } else {
        None
    }
}

fn is_direct_video_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".mp4")
        || lower.ends_with(".webm")
        || lower.ends_with(".ogv")
        || lower.ends_with(".m4v")
}

fn is_probable_image_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    let path_part = lower.split('?').next().unwrap_or(&lower);
    path_part.ends_with(".png")
        || path_part.ends_with(".jpg")
        || path_part.ends_with(".jpeg")
        || path_part.ends_with(".gif")
        || path_part.ends_with(".webp")
        || path_part.ends_with(".svg")
}

fn is_schedule_or_calendar_hint(url: &Url, host: &str, label: Option<&str>) -> bool {
    let haystack = format!(
        "{} {} {}",
        host,
        url.path().to_lowercase(),
        label.unwrap_or("").to_lowercase()
    );
    ["calendar", "schedule", "agenda", "timetable", "events", "booking"]
        .iter()
        .any(|kw| haystack.contains(kw))
}

fn non_empty(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn trim_trailing_punctuation(url: &str) -> &str {
    url.trim_end_matches(['.', ',', ';', ':', '!', '?'])
}

pub(crate) fn strip_fenced_code_blocks(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push('\n');
            continue;
        }
        if !in_fence {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_youtube_vimeo_direct_video_and_calendar_links() {
        let md = r#"
Watch @[embed](https://www.youtube.com/watch?v=dQw4w9WgXcQ)
Demo: [Vimeo clip](https://vimeo.com/12345678)
Local clip: ![video](https://cdn.example.org/clips/intro.mp4)
Schedule: [Team Schedule](https://team.example.org/schedule/week-50)
Docs: https://doc.rust-lang.org/book/
Ignored in code:
```
https://example.com/not-extracted
```
"#;
        let embeds = extract_embeds(md);
        assert_eq!(embeds.len(), 5);
        assert_eq!(embeds[0].kind, EmbedKind::YouTube);
        assert_eq!(
            embeds[0].embed_url.as_deref(),
            Some("https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ")
        );
        assert_eq!(embeds[1].kind, EmbedKind::Vimeo);
        assert_eq!(
            embeds[1].embed_url.as_deref(),
            Some("https://player.vimeo.com/video/12345678")
        );
        assert_eq!(embeds[2].kind, EmbedKind::DirectVideo);
        assert_eq!(embeds[3].kind, EmbedKind::ScheduleOrCalendar);
        assert_eq!(embeds[4].kind, EmbedKind::WebPage);
    }

    #[test]
    fn rejects_unsafe_schemes() {
        assert!(classify_url("javascript:alert(1)", None, true).is_none());
        assert!(classify_url("data:text/html,hi", None, true).is_none());
        assert!(classify_url("file:///etc/passwd", None, true).is_none());
    }
}
