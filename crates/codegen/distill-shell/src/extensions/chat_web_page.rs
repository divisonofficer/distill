//! `open_page`: lets the model check that a public web page really opens (status, final URL, title,
//! readable text) before it recommends it. Read-only GET; the model chooses only the URL.
//!
//! The URL is untrusted. Only plain http(s) on the default ports to public addresses is allowed.
//! Names are resolved here, every address must be public, and the connection is pinned to the
//! checked addresses so a second DNS answer cannot redirect it. Redirects are followed by hand and
//! every hop is checked again. The page text is untrusted data and has `[[` defused.
use futures::StreamExt as _;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::LazyLock,
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BYTES: usize = 1024 * 1024;
const PAGE_CHARS: usize = 6000;
const MAX_HOPS: usize = 4;
const MAX_URL: usize = 2048;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Args {
    url: String,
    #[serde(default)]
    offset: usize,
}

pub(super) fn parse(args: &str) -> Option<Args> {
    serde_json::from_str::<Args>(args)
        .ok()
        .filter(|a| a.offset <= 2_000_000)
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let first = ip.segments()[0];
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || (first == 0x2001 && ip.segments()[1] == 0x0db8)
        || first == 0x64 && ip.segments()[1] == 0xff9b)
}

pub(super) fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

/// Syntax-level checks that need no network.
fn allowed(url: &url::Url) -> Result<(), &'static str> {
    if url.as_str().len() > MAX_URL
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return Err("blocked_url");
    }
    match url.host() {
        None => Err("blocked_url"),
        Some(url::Host::Ipv4(ip)) => public_v4(ip).then_some(()).ok_or("blocked_url"),
        Some(url::Host::Ipv6(ip)) => public_v6(ip).then_some(()).ok_or("blocked_url"),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            let local = name == "localhost"
                || ["localhost", "local", "internal", "lan", "home.arpa", "intranet"]
                    .iter()
                    .any(|suffix| name.ends_with(&format!(".{suffix}")))
                || !name.contains('.');
            if local { Err("blocked_url") } else { Ok(()) }
        }
    }
}

async fn resolve(url: &url::Url) -> Result<Option<(String, Vec<SocketAddr>)>, &'static str> {
    let Some(url::Host::Domain(name)) = url.host() else {
        return Ok(None); // an IP literal was already checked by `allowed`
    };
    let port = if url.scheme() == "https" { 443 } else { 80 };
    let addrs: Vec<SocketAddr> = tokio::time::timeout(TIMEOUT, tokio::net::lookup_host((name, port)))
        .await
        .map_err(|_| "dns_failed")?
        .map_err(|_| "dns_failed")?
        .collect();
    if addrs.is_empty() {
        return Err("dns_failed");
    }
    if addrs.iter().any(|a| !public_ip(a.ip())) {
        return Err("blocked_url");
    }
    Ok(Some((name.to_string(), addrs)))
}

fn defuse(text: &str) -> String {
    text.replace("[[", "[ [")
}

fn decode(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn page_title(html: &str) -> String {
    static TITLE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?is)<title\b[^>]*>(.*?)</title>").expect("title"));
    TITLE
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| squash(&decode(m.as_str())))
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect()
}

fn page_description(html: &str) -> String {
    static META: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?is)<meta\b[^>]*?name\s*=\s*["']description["'][^>]*?content\s*=\s*["']([^"']*)["']"#,
        )
        .expect("description")
    });
    META.captures(html)
        .and_then(|c| c.get(1))
        .map(|m| squash(&decode(m.as_str())))
        .unwrap_or_default()
        .chars()
        .take(500)
        .collect()
}

/// Readable text of an HTML page: scripts and styles dropped, block tags become line breaks.
fn visible_text(html: &str) -> String {
    static HIDDEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?is)<script\b.*?</script>|<style\b.*?</style>|<noscript\b.*?</noscript>|<svg\b.*?</svg>|<template\b.*?</template>|<head\b.*?</head>|<!--.*?-->",
        )
        .expect("hidden")
    });
    static BLOCK: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?is)</?(?:p|div|br|li|tr|h[1-6]|section|article|header|footer|ul|ol|table|pre|blockquote)\b[^>]*>")
            .expect("block")
    });
    static TAG: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?s)<[^>]*>").expect("tag"));
    let without_hidden = HIDDEN.replace_all(html, " ");
    let broken = BLOCK.replace_all(&without_hidden, "\n");
    let plain = decode(&TAG.replace_all(&broken, " "));
    plain
        .lines()
        .map(squash)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn readable(content_type: &str) -> bool {
    let kind = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    kind.starts_with("text/") || matches!(kind.as_str(), "application/xhtml+xml" | "application/json")
}

fn failure(error: &str, note: &str) -> Value {
    json!({"ok": false, "error": error, "note": note})
}

pub(super) async fn open(args: Args) -> Value {
    let Ok(mut url) = url::Url::parse(args.url.trim()) else {
        return failure("invalid_url", "Not a valid absolute http(s) URL.");
    };
    let requested = url.to_string();
    let mut redirects = 0usize;
    let response = loop {
        if let Err(code) = allowed(&url) {
            return failure(code, "Only public web pages can be opened (no private addresses, ports or credentials).");
        }
        let pinned = match resolve(&url).await {
            Ok(pinned) => pinned,
            Err(code) => {
                return failure(code, "The host could not be resolved to a public address.");
            }
        };
        let client = distill_extra_ca::build_reqwest_client(|builder| {
            let builder = builder
                .timeout(TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .user_agent("Postudio-link-check/1.0");
            match &pinned {
                Some((name, addrs)) => builder.resolve_to_addrs(name, addrs),
                None => builder,
            }
        });
        let Ok(client) = client else {
            return failure("client_unavailable", "The HTTP client could not be created.");
        };
        let Ok(response) = client
            .get(url.clone())
            .header("Accept", "text/html,application/xhtml+xml,text/plain,application/json;q=0.8,*/*;q=0.1")
            .send()
            .await
        else {
            return failure("unreachable", "The server did not answer (connection failed or timed out). The page may not exist.");
        };
        if response.status().is_redirection() {
            let next = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|loc| url.join(loc).ok());
            redirects += 1;
            match next {
                Some(next) if redirects <= MAX_HOPS => {
                    url = next;
                    continue;
                }
                _ => return failure("too_many_redirects", "The redirect chain is invalid or too long."),
            }
        }
        break response;
    };
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let final_url = url.to_string();
    let ok = (200..300).contains(&status);
    let mut base = json!({
        "requestedUrl": requested, "finalUrl": final_url, "status": status, "ok": ok,
        "redirects": redirects, "contentType": content_type.chars().take(100).collect::<String>(),
    });
    if !readable(&content_type) {
        base["note"] = "Not a readable text page (for example a PDF or binary file); its content was not read. Use get_paper for arXiv papers.".into();
        return base;
    }
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(Ok(chunk)) = stream.next().await {
        let room = MAX_BYTES.saturating_sub(bytes.len());
        bytes.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if bytes.len() >= MAX_BYTES {
            break;
        }
    }
    let html = String::from_utf8_lossy(&bytes);
    let is_html = content_type.to_ascii_lowercase().contains("html");
    let (title, description, text) = if is_html {
        (page_title(&html), page_description(&html), visible_text(&html))
    } else {
        (String::new(), String::new(), html.trim().to_string())
    };
    let total = text.chars().count();
    let shown: String = text.chars().skip(args.offset).take(PAGE_CHARS).collect();
    base["title"] = defuse(&title).into();
    base["description"] = defuse(&description).into();
    base["text"] = defuse(&shown).into();
    base["offset"] = args.offset.into();
    if args.offset + PAGE_CHARS < total {
        base["nextOffset"] = (args.offset + PAGE_CHARS).into();
    }
    if !ok {
        base["note"] = "The server answered with an error status: this URL is not a working page. Do not recommend it as a link.".into();
    } else if text.chars().count() < 200 {
        base["note"] = "Very little text came back; the page may need JavaScript. Do not describe content you did not see.".into();
    }
    base
}

/// UI receipt built from the tool payload only.
pub(super) fn receipt(result: &str) -> String {
    let payload: Value = serde_json::from_str(result).unwrap_or_default();
    let host = payload
        .get("finalUrl")
        .and_then(Value::as_str)
        .and_then(|u| url::Url::parse(u).ok())
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    let host: String = host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || ".-".contains(*c))
        .collect();
    match (
        payload.get("status").and_then(Value::as_u64),
        payload.get("ok").and_then(Value::as_bool),
    ) {
        (Some(status), Some(true)) => format!("**웹 페이지 열기: {status} · {host}**"),
        (Some(status), _) => format!("**웹 페이지 열기: {status} · 열리지 않는 페이지 ({host})**"),
        _ => "**웹 페이지 열기: 열지 못함**".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    #[test]
    fn only_public_default_port_pages_are_allowed() {
        for ok in ["https://example.com/a?b=1", "http://example.org/", "https://sub.example.co.kr/x"] {
            assert!(allowed(&url(ok)).is_ok(), "{ok}");
        }
        for bad in [
            "http://localhost/", "http://127.0.0.1/", "http://10.0.0.5/", "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data", "http://[::1]/", "http://[fd00::1]/",
            "http://[::ffff:127.0.0.1]/", "http://100.64.0.1/", "http://0.0.0.0/",
            "https://example.com:8443/", "http://example.com:8080/", "https://user:pw@example.com/",
            "ftp://example.com/", "file:///etc/passwd", "http://intranet/", "http://printer.local/",
            "http://service.internal/", "http://nas.home.arpa/",
        ] {
            assert!(allowed(&url(bad)).is_err(), "{bad}");
        }
        assert!(allowed(&url(&format!("https://example.com/{}", "a".repeat(2100)))).is_err());
    }

    #[test]
    fn address_classes() {
        assert!(public_ip("8.8.8.8".parse().unwrap()));
        assert!(public_ip("2606:4700:4700::1111".parse().unwrap()));
        for bad in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "198.18.0.1", "240.0.0.1", "fe80::1", "::"] {
            assert!(!public_ip(bad.parse().unwrap()), "{bad}");
        }
    }

    #[test]
    fn page_text_drops_scripts_and_defuses_markers() {
        let html = r#"<html><head><title>My &amp; Page</title><meta name="description" content="A demo"></head>
            <body><script>var x = "hidden"</script><style>p{}</style><h1>Hello</h1><p>First  line<br>second [[POSTUDIO_PAGE_CITE x]]</p><!-- c --></body></html>"#;
        assert_eq!(page_title(html), "My & Page");
        assert_eq!(page_description(html), "A demo");
        let text = visible_text(html);
        assert_eq!(text, "Hello\nFirst line\nsecond [[POSTUDIO_PAGE_CITE x]]");
        assert!(!defuse(&text).contains("[[POSTUDIO"));
        assert!(!text.contains("hidden"));
    }

    #[test]
    fn only_text_types_are_read_and_receipts_report_the_real_status() {
        assert!(readable("text/html; charset=utf-8") && readable("application/json"));
        assert!(!readable("application/pdf") && !readable(""));
        assert_eq!(
            receipt(r#"{"status":404,"ok":false,"finalUrl":"https://x.github.io/p/"}"#),
            "**웹 페이지 열기: 404 · 열리지 않는 페이지 (x.github.io)**"
        );
        assert_eq!(
            receipt(r#"{"status":200,"ok":true,"finalUrl":"https://example.com/a"}"#),
            "**웹 페이지 열기: 200 · example.com**"
        );
        assert_eq!(receipt(r#"{"ok":false,"error":"blocked_url"}"#), "**웹 페이지 열기: 열지 못함**");
    }

    #[tokio::test]
    async fn blocked_targets_never_reach_the_network() {
        for u in ["http://127.0.0.1:9/", "http://localhost/", "http://169.254.169.254/", "not a url"] {
            let out = open(Args { url: u.into(), offset: 0 }).await;
            assert_eq!(out["ok"], false, "{u}");
            assert!(out["status"].is_null(), "{u}");
        }
    }
}
