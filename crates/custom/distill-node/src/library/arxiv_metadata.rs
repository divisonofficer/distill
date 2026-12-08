//! Display-only fallback for existing records lacking structured authors.
use serde::Serialize;
use std::{collections::BTreeMap, sync::LazyLock, time::Duration};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PaperMetadata {
    title: String,
    authors: Vec<String>,
    submitted_date: Option<String>,
    doi: Option<String>,
    /// Author-supplied arXiv field; no other service is consulted for this value.
    journal_ref: Option<String>,
    revisions: Vec<Revision>,
}
impl PaperMetadata {
    pub(super) fn title(&self) -> &str {
        &self.title
    }
    pub(super) fn authors(&self) -> &[String] {
        &self.authors
    }
    pub(super) fn doi(&self) -> Option<&str> {
        self.doi.as_deref()
    }
    pub(super) fn journal_ref(&self) -> Option<&str> {
        self.journal_ref.as_deref()
    }
}

#[derive(Clone, Serialize)]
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
static REQUESTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
type Cached = (std::time::Instant, PaperMetadata);
static CACHE: tokio::sync::Mutex<std::collections::BTreeMap<String, Cached>> =
    tokio::sync::Mutex::const_new(std::collections::BTreeMap::new());
const CACHE_TTL: Duration = Duration::from_secs(6 * 3600);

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
    if let Some((_, cached)) = CACHE
        .lock()
        .await
        .get(requested)
        .filter(|(at, _)| at.elapsed() < CACHE_TTL)
    {
        return Some(cached.clone());
    }
    // Queue briefly rather than dropping concurrent views of the same chat's papers.
    let _permit = tokio::time::timeout(Duration::from_secs(10), REQUESTS.acquire())
        .await
        .ok()?
        .ok()?;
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
    let parsed = parse_metadata(html)?;
    let mut cache = CACHE.lock().await;
    if cache.len() >= 512 {
        cache.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        if cache.len() >= 512 {
            cache.clear();
        }
    }
    cache.insert(
        requested.to_owned(),
        (std::time::Instant::now(), parsed.clone()),
    );
    Some(parsed)
}

/// Bounded batch for chat resources. Unfinished IDs are reported, never guessed.
pub(super) async fn batch(ids: Vec<String>) -> (BTreeMap<String, PaperMetadata>, Vec<String>) {
    let mut tasks = tokio::task::JoinSet::new();
    for id in ids.iter().cloned() {
        tasks.spawn(async move { (id.clone(), metadata(&id).await) });
    }
    let mut found = BTreeMap::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while let Ok(Some(Ok((id, value)))) = tokio::time::timeout_at(deadline, tasks.join_next()).await
    {
        if let Some(value) = value {
            found.insert(id, value);
        }
    }
    let pending = ids
        .into_iter()
        .filter(|id| !found.contains_key(id))
        .collect();
    (found, pending)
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
        journal_ref: journal_ref(html),
        revisions,
    })
}

fn journal_ref(html: &str) -> Option<String> {
    let (_, rest) =
        html.split_once("<td class=\"tablecell label\">Journal&nbsp;reference:</td>")?;
    let (_, rest) = rest.split_once("<td class=\"tablecell jref\">")?;
    let (raw, _) = rest.split_once("</td>")?;
    let value = decode(raw).split_whitespace().collect::<Vec<_>>().join(" ");
    (!value.is_empty()
        && value.len() <= 500
        && !value.contains('<')
        && !value.chars().any(char::is_control))
    .then_some(value)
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
    #[test]
    fn journal_reference_ignores_other_jref_rows() {
        let html = r#"<td class="tablecell label">Report&nbsp;number:</td><td class="tablecell jref">ANL-1</td><td class="tablecell label">Journal&nbsp;reference:</td>
<td class="tablecell jref">Phys.Rev.D76:013009,2007</td>"#;
        assert_eq!(
            super::journal_ref(html).as_deref(),
            Some("Phys.Rev.D76:013009,2007")
        );
    }
}
