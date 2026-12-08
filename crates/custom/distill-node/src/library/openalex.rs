//! Finds the arXiv copy of a formally published paper so it can open in the PDF viewer.
//! Accepted only for an exact normalized title plus an author-surname overlap.
use std::{
    collections::BTreeMap,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const ARXIV_SOURCE: &str = "S4306400194";
static CLIENT: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6))
        .user_agent("Postudio-References/1.0 (+https://github.com/divisonofficer/distill)")
        .build()
        .ok()
});
static CACHE: Mutex<BTreeMap<String, (Instant, Option<String>)>> =
    Mutex::const_new(BTreeMap::new());

fn fold(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

pub(super) async fn arxiv_copy(title: &str, authors: &[String]) -> Option<String> {
    let target = fold(title);
    if target.chars().count() < 16 || authors.is_empty() {
        return None;
    }
    if let Some((_, value)) = CACHE
        .lock()
        .await
        .get(&target)
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(6 * 3600))
    {
        return value.clone();
    }
    // Commas separate OpenAlex filters; the title search tolerates their removal.
    let query: String = title
        .chars()
        .map(|c| if c == ',' || c == ':' { ' ' } else { c })
        .collect();
    let mut url = reqwest::Url::parse("https://api.openalex.org/works").ok()?;
    url.query_pairs_mut()
        .append_pair(
            "filter",
            &format!("title.search:{query},locations.source.id:{ARXIV_SOURCE}"),
        )
        .append_pair("select", "title,locations,authorships")
        .append_pair("per-page", "5");
    let response = CLIENT
        .as_ref()?
        .get(url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let bytes = response.bytes().await.ok()?;
    if bytes.len() > 1024 * 1024 {
        return None;
    }
    let found = match_arxiv(&bytes, &target, authors);
    let mut cache = CACHE.lock().await;
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(target, (Instant::now(), found.clone()));
    found
}

fn match_arxiv(bytes: &[u8], target: &str, authors: &[String]) -> Option<String> {
    let data: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let surnames: Vec<String> = authors
        .iter()
        .filter_map(|name| {
            name.split_once(',')
                .map(|(family, _)| family)
                .or_else(|| name.split_whitespace().last())
        })
        .map(fold)
        .filter(|s| s.chars().count() >= 2)
        .collect();
    let mut ids: Vec<String> = Vec::new();
    for work in data["results"].as_array()?.iter().take(5) {
        if work["title"].as_str().map(fold).as_deref() != Some(target) {
            continue;
        }
        let shared = work["authorships"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["author"]["display_name"].as_str())
            .any(|name| {
                name.split_whitespace()
                    .last()
                    .map(fold)
                    .is_some_and(|last| surnames.contains(&last))
            });
        if !shared {
            continue;
        }
        for location in work["locations"].as_array().into_iter().flatten() {
            let Some(url) = location["landing_page_url"].as_str() else {
                continue;
            };
            let Some(rest) = url
                .strip_prefix("http://arxiv.org/abs/")
                .or_else(|| url.strip_prefix("https://arxiv.org/abs/"))
            else {
                continue;
            };
            let id = rest.trim_end_matches('/').to_owned();
            if super::exact_arxiv_id(&id) && !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    // Two different arXiv records for one title cannot be resolved safely.
    (ids.len() == 1).then(|| ids.remove(0))
}

#[cfg(test)]
mod tests {
    #[test]
    fn arxiv_copy_requires_exact_title_author_and_one_record() {
        let body = br#"{"results":[{"title":"Deep Residual Learning for Image Recognition","authorships":[{"author":{"display_name":"Kaiming He"}}],"locations":[{"landing_page_url":"http://arxiv.org/abs/1512.03385"}]},
            {"title":"Deep Residual Learning for Image Recognition: A Survey","authorships":[{"author":{"display_name":"Kaiming He"}}],"locations":[{"landing_page_url":"http://arxiv.org/abs/2201.00001"}]}]}"#;
        let target = super::fold("Deep Residual Learning for Image Recognition");
        assert_eq!(
            super::match_arxiv(body, &target, &["K. He".into()]).as_deref(),
            Some("1512.03385")
        );
        assert_eq!(
            super::match_arxiv(body, &target, &["Someone Else".into()]),
            None
        );
    }
}
