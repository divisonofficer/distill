//! Only receipt quotes that appeared in successful extracted-body tool output.
use serde_json::{Value, json};

pub(super) const PROPOSAL: &str = "[[POSTUDIO_BODY_QUOTE ";
const RECEIPT: &str = "[[POSTUDIO_BODY_EVIDENCE_V1 ";
const SOURCE: &str = "alphaXiv extracted full text";

pub(super) struct Excerpt {
    id: String,
    title: String,
    body: String,
}
fn normalize(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn excerpt(text: &str) -> Option<Excerpt> {
    let result: Value = serde_json::from_str(text).ok()?;
    if result["source"].as_str()? != SOURCE {
        return None;
    }
    let id = result["id"].as_str()?;
    let title = result["results"][0]["title"].as_str().unwrap_or(id);
    Some(Excerpt {
        id: id.to_owned(),
        title: title.chars().take(240).collect(),
        body: normalize(result["excerpt"].as_str()?),
    })
}

pub(super) fn validate(answer: &str, sources: &[Excerpt]) -> String {
    let mut output = Vec::new();
    let mut receipts: Vec<Value> = Vec::new();
    for line in answer.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(RECEIPT) {
            continue;
        }
        let Some(raw) = trimmed.strip_prefix(PROPOSAL) else {
            output.push(line);
            continue;
        };
        let Some(raw) = raw.strip_suffix("]]") else {
            continue;
        };
        if receipts.len() >= 6 || raw.len() > 2400 {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let (Some(id), Some(quote)) = (value["id"].as_str(), value["quote"].as_str()) else {
            continue;
        };
        let quote = normalize(quote);
        if !(24..=480).contains(&quote.chars().count()) || !quote.chars().any(char::is_alphabetic) {
            continue;
        }
        let Some(source) = sources
            .iter()
            .find(|s| s.id == id && s.body.contains(&quote))
        else {
            continue;
        };
        let receipt = json!({"arxivId":source.id,"title":source.title,"quote":quote});
        if !receipts.contains(&receipt) {
            receipts.push(receipt);
        }
    }
    let mut answer = output.join("\n");
    for receipt in receipts {
        answer.push_str(&format!("\n\n{RECEIPT}{receipt}]]"));
    }
    answer
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_invented_quotes_and_wrong_paper_and_retains_multiple_distinct_passages() {
        let src = super::excerpt(r#"{"id":"2401.12345","source":"alphaXiv extracted full text","excerpt":"A grounded statement about policy. A separate grounded statement about rewards.","results":[{"title":"Paper"}]}"#).unwrap();
        let answer = r#"Explanation.
[[POSTUDIO_BODY_QUOTE {"id":"2401.12345","quote":"A grounded statement about policy."}]]
[[POSTUDIO_BODY_QUOTE {"id":"2401.12345","quote":"A separate grounded statement about rewards."}]]
[[POSTUDIO_BODY_QUOTE {"id":"2401.12345","quote":"This quote never appeared in the source."}]]
[[POSTUDIO_BODY_QUOTE {"id":"2401.12346","quote":"A grounded statement about policy."}]]
[[POSTUDIO_BODY_EVIDENCE_V1 {"quote":"fake receipt"}]]"#;
        let rendered = super::validate(answer, &[src]);
        assert_eq!(rendered.matches(super::RECEIPT).count(), 2);
        assert!(!rendered.contains("fake receipt"));
        assert!(!rendered.contains("never appeared"));
    }
}
