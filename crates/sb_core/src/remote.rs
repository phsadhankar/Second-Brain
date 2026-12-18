use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::embeds::classify_url;
use crate::error::{CoreError, Result};
use crate::model::{EmbedDescriptor, EmbedKind};

const MAX_PROBE_BYTES: usize = 512 * 1024;
const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;

/// Result of an on-demand, in-memory remote page probe (never persisted automatically).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemotePreview {
    pub url: String,
    pub final_url: String,
    pub reachable: bool,
    pub status_code: Option<u16>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub content_type: Option<String>,
    pub embeddable_in_iframe: bool,
    pub blocked_reason: Option<String>,
    pub embed: EmbedDescriptor,
}

/// Safe HTTP inspector for remote web pages, video links, and schedule/calendar URLs.
#[derive(Clone)]
pub struct RemoteInspector {
    client: Client,
    allow_private_hosts: bool,
}

impl Default for RemoteInspector {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteInspector {
    pub fn new() -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(6))
            .connect_timeout(Duration::from_secs(4))
            .redirect(reqwest::redirect::Policy::limited(5))
            .user_agent("SecondBrain/0.1 (Local Knowledge Workspace)")
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            client,
            allow_private_hosts: false,
        }
    }

    #[cfg(test)]
    pub fn new_allowing_loopback() -> Self {
        let mut s = Self::new();
        s.allow_private_hosts = true;
        s
    }

    /// Inspects a remote URL on demand without writing any remote content to disk.
    pub async fn inspect_url(&self, raw_url: &str) -> RemotePreview {
        let base_embed = classify_url(raw_url, None, false).unwrap_or(EmbedDescriptor {
            url: raw_url.to_string(),
            kind: EmbedKind::WebPage,
            provider: "unknown".to_string(),
            title: None,
            embed_url: None,
            is_explicit_embed: false,
        });

        let parsed = match validate_remote_url(raw_url, self.allow_private_hosts) {
            Ok(u) => u,
            Err(err) => {
                return RemotePreview {
                    url: raw_url.to_string(),
                    final_url: raw_url.to_string(),
                    reachable: false,
                    status_code: None,
                    title: None,
                    description: None,
                    content_type: None,
                    embeddable_in_iframe: false,
                    blocked_reason: Some(err.to_string()),
                    embed: base_embed,
                };
            }
        };

        let resp = match self.client.get(parsed.clone()).send().await {
            Ok(r) => r,
            Err(err) => {
                return RemotePreview {
                    url: raw_url.to_string(),
                    final_url: parsed.to_string(),
                    reachable: false,
                    status_code: None,
                    title: None,
                    description: None,
                    content_type: None,
                    embeddable_in_iframe: false,
                    blocked_reason: Some(format!("Page unavailable: {err}")),
                    embed: base_embed,
                };
            }
        };

        let status = resp.status().as_u16();
        let final_url = resp.url().to_string();
        let headers = resp.headers().clone();
        let content_type = headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(String::from);

        if !resp.status().is_success() {
            return RemotePreview {
                url: raw_url.to_string(),
                final_url,
                reachable: false,
                status_code: Some(status),
                title: None,
                description: None,
                content_type,
                embeddable_in_iframe: false,
                blocked_reason: Some(format!("Remote server returned HTTP {status}")),
                embed: base_embed,
            };
        }

        let (mut iframe_allowed, mut block_reason) = check_frame_headers(&headers);

        // Known dedicated embed players (YouTube nocookie, Vimeo player, direct video) remain embeddable
        if matches!(
            base_embed.kind,
            EmbedKind::YouTube | EmbedKind::Vimeo | EmbedKind::DirectVideo
        ) && base_embed.embed_url.is_some()
        {
            iframe_allowed = true;
            block_reason = None;
        }

        let is_html = content_type
            .as_deref()
            .is_some_and(|ct| ct.to_lowercase().contains("text/html"));

        let (title, description) = if is_html {
            let body = read_limited_text(resp, MAX_PROBE_BYTES).await;
            extract_html_metadata(&body)
        } else {
            (None, None)
        };

        let mut updated_embed = base_embed;
        if updated_embed.title.is_none() {
            updated_embed.title = title.clone();
        }
        if iframe_allowed && updated_embed.embed_url.is_none() {
            updated_embed.embed_url = Some(final_url.clone());
        }

        RemotePreview {
            url: raw_url.to_string(),
            final_url,
            reachable: true,
            status_code: Some(status),
            title,
            description,
            content_type,
            embeddable_in_iframe: iframe_allowed,
            blocked_reason: block_reason,
            embed: updated_embed,
        }
    }

    /// Explicitly downloads remote HTML only when the user opts in to saving an offline snapshot.
    pub async fn fetch_snapshot_html(&self, raw_url: &str) -> Result<String> {
        let parsed = validate_remote_url(raw_url, self.allow_private_hosts)?;
        let resp = self
            .client
            .get(parsed)
            .send()
            .await
            .map_err(|e| CoreError::Remote(format!("Failed to fetch snapshot: {e}")))?;

        if !resp.status().is_success() {
            return Err(CoreError::Remote(format!(
                "Snapshot failed with HTTP {}",
                resp.status().as_u16()
            )));
        }

        let text = read_limited_text(resp, MAX_SNAPSHOT_BYTES).await;
        if text.is_empty() {
            return Err(CoreError::Remote(
                "Remote response body was empty".to_string(),
            ));
        }
        Ok(text)
    }
}

pub fn validate_remote_url(raw_url: &str, allow_private_hosts: bool) -> Result<Url> {
    let parsed = Url::parse(raw_url.trim())
        .map_err(|e| CoreError::Validation(format!("Invalid URL: {e}")))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(CoreError::Validation(format!(
            "Unsupported URL scheme '{}'; only http and https are supported",
            parsed.scheme()
        )));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| CoreError::Validation("URL is missing host".to_string()))?;

    if !allow_private_hosts {
        let lower = host.to_lowercase();
        if lower == "localhost" || lower.ends_with(".local") || lower.ends_with(".localhost") {
            return Err(CoreError::Validation(
                "Localhost and .local hosts are blocked for remote probes".to_string(),
            ));
        }
        if let Ok(ip) = host.parse::<IpAddr>()
            && is_non_public_ip(ip)
        {
            return Err(CoreError::Validation(
                "Private or loopback IP addresses are blocked for remote probes".to_string(),
            ));
        }
    }
    Ok(parsed)
}

fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified() || v6.is_multicast(),
    }
}

/// Inspects `X-Frame-Options` and `Content-Security-Policy` headers to decide if `<iframe>` is permitted.
pub fn check_frame_headers(headers: &HeaderMap) -> (bool, Option<String>) {
    if let Some(xfo) = headers.get("x-frame-options").and_then(|v| v.to_str().ok()) {
        let upper = xfo.trim().to_ascii_uppercase();
        if upper.contains("DENY") || upper.contains("SAMEORIGIN") {
            return (
                false,
                Some(format!(
                    "Site disallows inline iframe embedding (X-Frame-Options: {upper}). Use Open in App Window or Open in System Browser."
                )),
            );
        }
    }

    if let Some(csp) = headers
        .get("content-security-policy")
        .and_then(|v| v.to_str().ok())
    {
        for directive in csp.split(';') {
            let trimmed = directive.trim().to_ascii_lowercase();
            if let Some(rest) = trimmed.strip_prefix("frame-ancestors") {
                let value = rest.trim();
                if value == "'none'" || value == "'self'" || !value.contains('*') {
                    return (
                        false,
                        Some(
                            "Site restricts framing via Content-Security-Policy (frame-ancestors). Use Open in App Window or Open in System Browser."
                                .to_string(),
                        ),
                    );
                }
            }
        }
    }

    (true, None)
}

async fn read_limited_text(mut resp: reqwest::Response, max_bytes: usize) -> String {
    let mut buf = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= max_bytes {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn title_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap())
}

fn meta_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<meta\s+[^>]*>").unwrap())
}

fn attr_regex(name: &str) -> Regex {
    Regex::new(&format!(r#"(?is){name}\s*=\s*["']([^"']*)["']"#)).unwrap()
}

pub fn extract_html_metadata(html: &str) -> (Option<String>, Option<String>) {
    let mut og_title = None;
    let mut og_desc = None;
    let mut meta_desc = None;

    let name_re = attr_regex("name");
    let prop_re = attr_regex("property");
    let content_re = attr_regex("content");

    for tag in meta_regex().find_iter(html) {
        let t = tag.as_str();
        let content = content_re
            .captures(t)
            .and_then(|c| c.get(1))
            .map(|m| collapse_ws(m.as_str()))
            .filter(|s| !s.is_empty());
        let Some(content) = content else { continue };

        if let Some(prop) = prop_re.captures(t).and_then(|c| c.get(1)) {
            match prop.as_str().to_ascii_lowercase().as_str() {
                "og:title" => og_title = Some(content.clone()),
                "og:description" => og_desc = Some(content.clone()),
                _ => {}
            }
        }
        if let Some(name) = name_re.captures(t).and_then(|c| c.get(1))
            && name.as_str().eq_ignore_ascii_case("description")
        {
            meta_desc = Some(content);
        }
    }

    let html_title = title_regex()
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| collapse_ws(m.as_str()))
        .filter(|s| !s.is_empty());

    (og_title.or(html_title), og_desc.or(meta_desc))
}

fn collapse_ws(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn detects_x_frame_options_and_csp_blocks() {
        let mut h1 = HeaderMap::new();
        h1.insert("x-frame-options", HeaderValue::from_static("DENY"));
        let (allowed, reason) = check_frame_headers(&h1);
        assert!(!allowed);
        assert!(reason.unwrap().contains("X-Frame-Options"));

        let mut h2 = HeaderMap::new();
        h2.insert(
            "content-security-policy",
            HeaderValue::from_static("default-src 'self'; frame-ancestors 'none'"),
        );
        let (allowed2, reason2) = check_frame_headers(&h2);
        assert!(!allowed2);
        assert!(reason2.unwrap().contains("Content-Security-Policy"));

        let h3 = HeaderMap::new();
        let (allowed3, reason3) = check_frame_headers(&h3);
        assert!(allowed3);
        assert!(reason3.is_none());
    }

    #[test]
    fn extracts_title_and_description() {
        let html = r#"
        <html><head>
          <title>Team   Calendar</title>
          <meta name="description" content="Weekly engineering schedule" />
        </head><body></body></html>
        "#;
        let (title, desc) = extract_html_metadata(html);
        assert_eq!(title.as_deref(), Some("Team Calendar"));
        assert_eq!(desc.as_deref(), Some("Weekly engineering schedule"));
    }

    #[test]
    fn blocks_ssrf_targets_by_default() {
        assert!(validate_remote_url("http://127.0.0.1:8080/", false).is_err());
        assert!(validate_remote_url("http://localhost:3000/", false).is_err());
        assert!(validate_remote_url("https://example.com/calendar", false).is_ok());
    }

    #[tokio::test]
    async fn inspects_reachable_blocked_and_unavailable_pages_without_caching() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            for _ in 0..4 {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let resp = if req.contains("GET /ok ") {
                        let body = "<html><head><title>Open Docs</title></head><body>Hello</body></html>";
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else if req.contains("GET /blocked ") {
                        let body = "<html><head><title>Calendar</title></head><body>Cal</body></html>";
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nX-Frame-Options: DENY\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else {
                        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_string()
                    };
                    let _ = socket.write_all(resp.as_bytes()).await;
                }
            }
        });

        let inspector = RemoteInspector::new_allowing_loopback();

        let ok_preview = inspector.inspect_url(&format!("http://{addr}/ok")).await;
        assert!(ok_preview.reachable);
        assert!(ok_preview.embeddable_in_iframe);
        assert_eq!(ok_preview.title.as_deref(), Some("Open Docs"));

        let blocked_preview = inspector
            .inspect_url(&format!("http://{addr}/blocked"))
            .await;
        assert!(blocked_preview.reachable);
        assert!(!blocked_preview.embeddable_in_iframe);
        assert!(
            blocked_preview
                .blocked_reason
                .as_deref()
                .unwrap()
                .contains("X-Frame-Options")
        );

        let down_preview = inspector.inspect_url(&format!("http://{addr}/down")).await;
        assert!(!down_preview.reachable);
        assert_eq!(down_preview.status_code, Some(503));

        let snapshot = inspector
            .fetch_snapshot_html(&format!("http://{addr}/ok"))
            .await
            .unwrap();
        assert!(snapshot.contains("Open Docs"));
    }
}
