//! Display-only fallback for existing records lacking structured authors.
use serde::Serialize;
use std::{sync::LazyLock, time::Duration};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PaperMetadata {
    title: String,
    authors: Vec<String>,
    submitted_date: Option<String>,
    doi: Option<String>,
    revisions: Vec<Revision>,
}

#[derive(Serialize)]
struct Revision {
    version: String,
    date: String,
}

const MAX_HTML: usize = 512 * 1024;
static HTTP: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .user_agent("Postudio-Arxiv-Metadata/1.0")
        .build()
        .ok()
});
static REQUESTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

pub(super) async fn authors(id: &str) -> Option<Vec<String>> {
    Some(metadata(id).await?.authors)
}

pub(super) async fn metadata(id: &str) -> Option<PaperMetadata> {
    let normalized = super::normalize_arxiv_id(id).ok()?;
    let requested = if id.starts_with(&normalized) {
        id
    } else {
        &normalized
    };
    let _permit = REQUESTS.try_acquire().ok()?;
    let mut response = HTTP
        .as_ref()?
        .get(format!("https://arxiv.org/abs/{requested}"))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    if response.status() != reqwest::StatusCode::OK {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len().saturating_add(chunk.len()) > MAX_HTML {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    let html = std::str::from_utf8(&body).ok()?;
    let reported = meta(html, "citation_arxiv_id")?;
    if super::normalize_arxiv_id(&reported).ok()? != normalized {
        return None;
    }
    parse_metadata(html)
}

fn decode(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn meta(html: &str, name: &str) -> Option<String> {
    let (head, _) = html.split_once("</head>")?;
    let prefix = format!("<meta name=\"{name}\" content=\"");
    let (_, rest) = head.split_once(&prefix)?;
    let (raw, _) = rest.split_once('"')?;
    let value = decode(raw).trim().to_owned();
    (!value.is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control))
        .then_some(value)
}

fn parse_metadata(html: &str) -> Option<PaperMetadata> {
    let mut revisions = Vec::new();
    if let Some((_, history)) = html.split_once("<div class=\"submission-history\">")
        && let Some((history, _)) = history.split_once("</div>")
    {
        for line in history.split("<strong>[v").skip(1).take(100) {
            let Some((version, rest)) = line.split_once("]</strong>") else {
                continue;
            };
            if version.is_empty()
                || version.len() > 6
                || !version.bytes().all(|b| b.is_ascii_digit())
            {
                continue;
            }
            let Some((date, _)) = rest.split_once(" UTC") else {
                continue;
            };
            let date = date.trim();
            if date.len() > 48
                || !date
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" ,:".contains(&b))
            {
                continue;
            }
            revisions.push(Revision {
                version: format!("v{version}"),
                date: format!("{date} UTC"),
            });
        }
    }
    Some(PaperMetadata {
        title: meta(html, "citation_title")?,
        authors: parse_authors(html),
        submitted_date: meta(html, "citation_date"),
        doi: meta(html, "citation_doi").and_then(|doi| super::normalize_doi(&doi).ok()),
        revisions,
    })
}

fn parse_authors(html: &str) -> Vec<String> {
    let head = html
        .split_once("</head>")
        .map(|(head, _)| head)
        .unwrap_or("");
    head.split("<meta name=\"citation_author\" content=\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"').map(|(value, _)| value))
        .map(decode)
        .map(|name| name.trim().to_owned())
        .filter(|name| {
            name.chars().any(char::is_alphabetic)
                && !name.chars().any(char::is_control)
                && name.len() <= 256
        })
        .take(250)
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn authors_are_taken_only_from_citation_metadata_in_the_head() {
        let html = r#"<head><meta name="citation_author" content="Roth, Pascal"/><meta name="citation_author" content=":"/><meta name="citation_author" content="Lab &amp; Co"/></head><body><meta name="citation_author" content="Ignore me"/></body>"#;
        assert_eq!(super::parse_authors(html), ["Roth, Pascal", "Lab & Co"]);
    }
}
