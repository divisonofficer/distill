//! Small exact-DOI lookup; only bibliography metadata from the fixed registry.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Semaphore};

#[derive(Clone, Serialize)]
pub(super) struct Bibliography {
    pub(super) title: String,
    pub(super) authors: Vec<String>,
    pub(super) venue: Option<String>,
    pub(super) year: Option<u32>,
}
#[derive(Deserialize)]
struct Envelope {
    message: Work,
}
#[derive(Deserialize)]
struct Work {
    #[serde(rename = "DOI", alias = "doi")]
    doi: String,
    title: Vec<String>,
    #[serde(default)]
    author: Vec<Author>,
    #[serde(default, rename = "container-title")]
    venue: Vec<String>,
    published: Option<Date>,
}
#[derive(Deserialize)]
struct Author {
    given: Option<String>,
    family: Option<String>,
    name: Option<String>,
}
#[derive(Deserialize)]
struct Date {
    #[serde(rename = "date-parts")]
    parts: Vec<Vec<u32>>,
}

static CLIENT: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .user_agent("Postudio-References/1.0 (+https://github.com/divisonofficer/distill)")
        .build()
        .ok()
});
static QUEUE: Semaphore = Semaphore::const_new(4);
static IDENTIFIED: Mutex<BTreeMap<String, (Instant, Vec<Identified>)>> =
    Mutex::const_new(BTreeMap::new());
static SEARCHES: Mutex<BTreeMap<String, (Instant, Vec<Published>)>> =
    Mutex::const_new(BTreeMap::new());
static CACHE: Mutex<BTreeMap<String, (Instant, Bibliography)>> = Mutex::const_new(BTreeMap::new());

pub(super) async fn lookup(doi: &str) -> Option<Bibliography> {
    if let Some((_, value)) = CACHE
        .lock()
        .await
        .get(doi)
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(3600))
    {
        return Some(value.clone());
    }
    let _permit = QUEUE.try_acquire().ok()?;
    let url = format!(
        "https://api.crossref.org/works/{}",
        urlencoding::encode(doi)
    );
    let mut response = CLIENT
        .as_ref()?
        .get(url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    if response.status() != reqwest::StatusCode::OK {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > 512 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let data = parse(doi, &bytes)?;
    let mut cache = CACHE.lock().await;
    if cache.len() >= 128
        && let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(id, _)| id.clone())
    {
        cache.remove(&oldest);
    }
    cache.insert(doi.to_owned(), (Instant::now(), data.clone()));
    Some(data)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Published {
    pub(super) venue: String,
    year: Option<u32>,
    pub(super) doi: String,
    kind: String,
}
#[derive(Deserialize)]
struct SearchEnvelope {
    message: SearchItems,
}
#[derive(Deserialize)]
struct SearchItems {
    #[serde(default)]
    items: Vec<serde_json::Value>,
}
#[derive(Deserialize)]
struct SearchWork {
    #[serde(rename = "DOI")]
    doi: String,
    #[serde(default)]
    title: Vec<String>,
    #[serde(default)]
    author: Vec<Author>,
    #[serde(default, rename = "container-title")]
    venue: Vec<String>,
    #[serde(rename = "type")]
    kind: String,
    issued: Option<serde_json::Value>,
}
fn fold(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}
/// Exact normalized title plus an author-family overlap. Search ranking alone never qualifies.
pub(super) async fn published_versions(title: &str, families: &[String]) -> Option<Vec<Published>> {
    let target = fold(title);
    if target.len() < 12 || families.is_empty() {
        return None;
    }
    let _permit = QUEUE.try_acquire().ok()?;
    let mut url = reqwest::Url::parse("https://api.crossref.org/works").ok()?;
    url.query_pairs_mut()
        .append_pair("query.bibliographic", title)
        .append_pair("query.author", &families[0])
        .append_pair("rows", "10")
        .append_pair("select", "DOI,title,author,container-title,type,issued");
    let key = format!("{target}\u{0}{}", fold(&families[0]));
    if let Some((_, found)) = SEARCHES
        .lock()
        .await
        .get(&key)
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(3600))
    {
        return Some(found.clone());
    }
    // The public registry pool returns 429 under bursts; back off briefly, then report unavailable.
    let client = CLIENT.as_ref()?;
    let mut sent = None;
    for attempt in 0..3u64 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(700 * attempt)).await;
        }
        match client
            .get(url.clone())
            .timeout(Duration::from_secs(8))
            .send()
            .await
        {
            Ok(response) if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => continue,
            Ok(response) => {
                sent = Some(response);
                break;
            }
            Err(_) => continue,
        }
    }
    let mut response = sent?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > 1024 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let found = match_published(&bytes, &target, families);
    let mut cache = SEARCHES.lock().await;
    if cache.len() >= 128 {
        cache.clear();
    }
    cache.insert(key, (Instant::now(), found.clone()));
    Some(found)
}
/// Identify a bibliography row without an identifier. The registry's ranking only proposes;
/// the full title must occur in the row, an author name must occur in it, and years must agree.
pub(super) async fn identify_reference(text: &str) -> Option<Vec<Identified>> {
    let reference: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(24..=2000).contains(&reference.len()) {
        return None;
    }
    let key = format!("ref\u{0}{}", fold(&reference));
    if let Some((_, found)) = IDENTIFIED
        .lock()
        .await
        .get(&key)
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(3600))
    {
        return Some(found.clone());
    }
    let _permit = QUEUE.try_acquire().ok()?;
    let mut url = reqwest::Url::parse("https://api.crossref.org/works").ok()?;
    url.query_pairs_mut()
        .append_pair("query.bibliographic", &reference)
        .append_pair("rows", "5")
        .append_pair("select", "DOI,title,author,container-title,type,issued");
    let bytes = fetch_search(url).await?;
    let found = match_reference(&bytes, &reference);
    let mut cache = IDENTIFIED.lock().await;
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(key, (Instant::now(), found.clone()));
    Some(found)
}
#[derive(Clone, Serialize)]
pub(super) struct Identified {
    doi: String,
    title: String,
    authors: Vec<String>,
    venue: Option<String>,
    year: Option<u32>,
}
fn match_reference(bytes: &[u8], reference: &str) -> Vec<Identified> {
    let Ok(found) = serde_json::from_slice::<SearchEnvelope>(bytes) else {
        return Vec::new();
    };
    let folded = fold(reference);
    let words: Vec<String> = reference
        .split(|c: char| !c.is_alphanumeric())
        .map(fold)
        .filter(|w| w.chars().count() >= 3)
        .collect();
    let years: Vec<u32> = reference
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .filter(|y| (1900..=2100).contains(y))
        .collect();
    let mut result: Vec<Identified> = Vec::new();
    for work in found
        .message
        .items
        .into_iter()
        .filter_map(|item| serde_json::from_value::<SearchWork>(item).ok())
    {
        let Ok(doi) = super::normalize_doi(&work.doi) else {
            continue;
        };
        let Some(title) = work.title.iter().find_map(|t| bounded(t)) else {
            continue;
        };
        let year = work
            .issued
            .as_ref()
            .and_then(|d| d["date-parts"][0][0].as_u64())
            .and_then(|y| u32::try_from(y).ok());
        let author_seen = work.author.iter().any(|a| {
            [a.family.as_deref(), a.given.as_deref(), a.name.as_deref()]
                .into_iter()
                .flatten()
                .flat_map(|name| name.split(|c: char| !c.is_alphanumeric()))
                .map(fold)
                .any(|token| token.chars().count() >= 3 && words.contains(&token))
        });
        if fold(&title).chars().count() < 16
            || !folded.contains(&fold(&title))
            || !author_seen
            || year.is_some_and(|y| !years.is_empty() && !years.contains(&y))
            || result.iter().any(|r| r.doi == doi)
        {
            continue;
        }
        let authors = work
            .author
            .iter()
            .take(30)
            .filter_map(|a| {
                bounded(&a.name.clone().unwrap_or_else(|| {
                    format!(
                        "{} {}",
                        a.given.clone().unwrap_or_default(),
                        a.family.clone().unwrap_or_default()
                    )
                }))
            })
            .collect();
        result.push(Identified {
            doi,
            title,
            authors,
            venue: work.venue.iter().find_map(|v| bounded(v)),
            year,
        });
    }
    // A short title contained in a longer verified title ("Time delay estimation" inside
    // "Coherence and time delay estimation") is the weaker match; so is a candidate with
    // no registry year when another one confirms the row's year.
    let dominated = |a: &Identified, b: &Identified| {
        let (ta, tb) = (fold(&a.title), fold(&b.title));
        (tb.len() > ta.len() && tb.contains(&ta))
            || (a.year.is_none() && b.year.is_some_and(|y| years.contains(&y)))
    };
    let kept: Vec<Identified> = result
        .iter()
        .filter(|a| !result.iter().any(|b| dominated(a, b)))
        .cloned()
        .collect();
    kept
}

/// Shared registry GET with brief backoff for the public pool's 429 responses.
async fn fetch_search(url: reqwest::Url) -> Option<Vec<u8>> {
    let client = CLIENT.as_ref()?;
    let mut sent = None;
    for attempt in 0..3u64 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(700 * attempt)).await;
        }
        match client
            .get(url.clone())
            .timeout(Duration::from_secs(8))
            .send()
            .await
        {
            Ok(response) if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => continue,
            Ok(response) => {
                sent = Some(response);
                break;
            }
            Err(_) => continue,
        }
    }
    let mut response = sent?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > 1024 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

fn match_published(bytes: &[u8], target: &str, families: &[String]) -> Vec<Published> {
    let Ok(found) = serde_json::from_slice::<SearchEnvelope>(bytes) else {
        return Vec::new();
    };
    let wanted: Vec<String> = families
        .iter()
        .take(6)
        .map(|f| fold(f))
        .filter(|f| f.len() >= 2)
        .collect();
    let mut result: Vec<Published> = Vec::new();
    // One malformed registry row (for example a null date part) must not hide the rest.
    for work in found
        .message
        .items
        .into_iter()
        .filter_map(|item| serde_json::from_value::<SearchWork>(item).ok())
    {
        let Ok(doi) = super::normalize_doi(&work.doi) else {
            continue;
        };
        // 10.48550 is arXiv's own DOI and does not indicate formal publication.
        if doi.starts_with("10.48550/")
            || !matches!(
                work.kind.as_str(),
                "journal-article" | "proceedings-article" | "book-chapter"
            )
            || !work.title.iter().any(|t| fold(t) == target)
            || !work
                .author
                .iter()
                .filter_map(|a| a.family.as_deref())
                .any(|f| wanted.contains(&fold(f)))
        {
            continue;
        }
        // Springer-style rows list the book series first ("Lecture Notes in Computer Science");
        // the proceedings volume ("Computer Vision – ECCV 2020") is the venue a reader expects.
        let series = |name: &str| {
            [
                "lecture notes in",
                "communications in computer",
                "advances in intelligent systems",
                "springer proceedings in",
            ]
            .iter()
            .any(|prefix| name.to_lowercase().starts_with(prefix))
        };
        let Some(venue) = work
            .venue
            .iter()
            .filter(|s| !series(s))
            .chain(work.venue.iter())
            .find_map(|s| bounded(s))
        else {
            continue;
        };
        if venue.to_lowercase().contains("arxiv") || result.iter().any(|p| p.doi == doi) {
            continue;
        }
        let year = work
            .issued
            .as_ref()
            .and_then(|d| d["date-parts"][0][0].as_u64())
            .and_then(|y| u32::try_from(y).ok())
            .filter(|y| (1900..=3000).contains(y));
        result.push(Published {
            venue,
            year,
            doi,
            kind: work.kind,
        });
        if result.len() == 4 {
            break;
        }
    }
    result
}

fn bounded(s: &str) -> Option<String> {
    let value: String = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(500)
        .collect();
    (!value.is_empty() && !value.chars().any(char::is_control)).then_some(value)
}
fn parse(doi: &str, body: &[u8]) -> Option<Bibliography> {
    let work = serde_json::from_slice::<Envelope>(body).ok()?.message;
    if super::normalize_doi(&work.doi).ok()?.as_str() != doi {
        return None;
    }
    let title = work.title.iter().find_map(|s| bounded(s))?;
    let authors = work
        .author
        .into_iter()
        .take(100)
        .filter_map(|a| {
            let name = a.name.unwrap_or_else(|| {
                format!(
                    "{} {}",
                    a.given.unwrap_or_default(),
                    a.family.unwrap_or_default()
                )
            });
            bounded(&name)
        })
        .collect();
    Some(Bibliography {
        title,
        authors,
        venue: work.venue.iter().find_map(|s| bounded(s)),
        year: work
            .published
            .as_ref()
            .and_then(|d| d.parts.first())
            .and_then(|x| x.first())
            .copied()
            .filter(|&y| (1000..=3000).contains(&y)),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn reference_identification_needs_title_author_and_year_in_the_row() {
        let row = "[4] Zhou, Yu, and Gregory S. Chirikjian. \u{201d}Probabilistic models of deadreckoning error in nonholonomic mobile robots.\u{201d} In 2003 IEEE International Conference on Robotics and Automation, pp. 1594-1599. IEEE, 2003.";
        let body = br#"{"message":{"items":[
          {"DOI":"10.1109/ROBOT.2003.1241822","title":["Probabilistic models of dead-reckoning error in nonholonomic mobile robots"],"author":[{"family":"Yu Zhou"}],"container-title":["ICRA"],"type":"proceedings-article","issued":{"date-parts":[[null]]}},
          {"DOI":"10.1/a","title":["Formation control of nonholonomic mobile robots"],"author":[{"family":"Zhou"}],"type":"proceedings-article"},
          {"DOI":"10.1/b","title":["Probabilistic models of dead-reckoning error in nonholonomic mobile robots"],"author":[{"family":"Unrelated"}],"type":"journal-article"},
          {"DOI":"10.1/c","title":["Probabilistic models of dead-reckoning error in nonholonomic mobile robots"],"author":[{"family":"Zhou"}],"type":"journal-article","issued":{"date-parts":[[2019]]}}]}}"#;
        let found = super::match_reference(body, row);
        assert_eq!(
            found.iter().map(|f| f.doi.as_str()).collect::<Vec<_>>(),
            ["10.1109/robot.2003.1241822"]
        );
    }
    #[test]
    fn published_versions_require_title_and_author_and_exclude_arxiv() {
        let body = br#"{"message":{"items":[
          {"DOI":"10.1109/CVPR.2016.90","title":["Deep Residual Learning for Image Recognition"],"author":[{"family":"He"}],"container-title":["CVPR"],"type":"proceedings-article","issued":{"date-parts":[[2016]]}},
          {"DOI":"10.48550/arXiv.1512.03385","title":["Deep Residual Learning for Image Recognition"],"author":[{"family":"He"}],"container-title":["arXiv"],"type":"posted-content"},
          {"DOI":"10.1/x","title":["Deep Residual Learning for Image Recognition: A Survey"],"author":[{"family":"He"}],"container-title":["J"],"type":"journal-article"},
          {"DOI":"10.1007/978-3-030-58604-1_7","title":["Deep Residual Learning for Image Recognition"],"author":[{"family":"Zhang"}],"container-title":["Lecture Notes in Computer Science","Computer Vision \u2013 ECCV 2020"],"type":"book-chapter"},
          {"DOI":"10.1/z","title":["Other"],"type":"dissertation","issued":{"date-parts":[[null]]}},
          {"DOI":"10.1/y","title":["Deep residual learning for image recognition"],"author":[{"family":"Someone"}],"container-title":["J"],"type":"journal-article"}]}}"#;
        let found = super::match_published(
            body,
            &super::fold("Deep Residual Learning for Image Recognition"),
            &["He".into(), "Zhang".into()],
        );
        assert_eq!(
            found.iter().map(|p| p.doi.as_str()).collect::<Vec<_>>(),
            ["10.1109/cvpr.2016.90", "10.1007/978-3-030-58604-1_7"]
        );
        assert_eq!(found[1].venue, "Computer Vision \u{2013} ECCV 2020");
    }
    #[test]
    fn consumes_only_metadata_for_matching_doi() {
        let body = br#"{"message":{"doi":"10.1016/a(b)","title":["A  paper"],"author":[{"given":"L.","family":"Buck"}],"published":{"date-parts":[[1991,4]]}}}"#;
        let result = super::parse("10.1016/a(b)", body).unwrap();
        assert_eq!(result.title, "A paper");
        assert_eq!(result.authors, ["L. Buck"]);
        assert_eq!(result.year, Some(1991));
        assert!(super::parse("10.1016/other", body).is_none());
    }
}
