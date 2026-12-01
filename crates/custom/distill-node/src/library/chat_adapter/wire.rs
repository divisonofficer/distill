//! Metadata-only wire contract shared with the shell tool executor. Never parse receipts/Markdown.
use serde::{Deserialize, Serialize};

pub const MAX_RESULT_BYTES: usize = 96 * 1024;
pub const MAX_PAPERS: usize = 6;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PaperTool {
    SearchPapers,
    GetPaper,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionContext {
    pub request_id: String,
    pub tool_call_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub at_unix_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapturedPaper {
    pub title: String,
    pub arxiv_id: String,
    pub published_at: Option<String>,
}

/// Transport only this projection, never excerpts, model messages, notes or arbitrary tool JSON.
/// Auth/owner, request lifetime and execution identity are checked by the receiving node.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureEvent {
    pub schema_version: u8,
    pub context: ExecutionContext,
    pub tool: PaperTool,
    pub papers: Vec<CapturedPaper>,
}

fn token(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control)
}
fn valid_id(s: &str) -> bool {
    if s.len() > 80 {
        return false;
    }
    let base = if let Some((base, version)) = s.rsplit_once('v') {
        if version.parse::<u32>().ok().filter(|v| *v > 0).is_none()
            || !version.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
        base
    } else {
        s
    };
    base.split_once('.').is_some_and(|(a, b)| {
        a.len() == 4
            && (4..=5).contains(&b.len())
            && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
            && a[2..].parse::<u8>().is_ok_and(|m| (1..=12).contains(&m))
    })
}
impl CaptureEvent {
    pub fn validate(&self) -> Result<(), &'static str> {
        let c = &self.context;
        if self.schema_version != 1
            || ![&c.request_id, &c.tool_call_id, &c.chat_id, &c.message_id]
                .into_iter()
                .all(|s| token(s))
            || c.at_unix_ms > i64::MAX as u64
            || self.papers.len() > MAX_PAPERS
            || (self.tool == PaperTool::GetPaper && self.papers.len() != 1)
        {
            return Err("invalid_capture_event");
        }
        for p in &self.papers {
            if p.title.trim().is_empty()
                || p.title.len() > 4096
                || !valid_id(&p.arxiv_id)
                || p.published_at
                    .as_ref()
                    .is_some_and(|s| s.len() > 64 || s.chars().any(char::is_control))
            {
                return Err("invalid_capture_metadata");
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchResult {
    query: String,
    count: usize,
    results: Vec<SearchPaper>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchPaper {
    id: String,
    title: String,
    published: String,
    excerpt: String,
    url: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BodyResult {
    source: String,
    id: String,
    offset: usize,
    next_offset: Option<usize>,
    total_chars: usize,
    excerpt: String,
    results: Vec<BodyPaper>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyPaper {
    title: String,
    url: String,
    // Current get_paper may enrich the receipt with a bounded official arXiv citation.
    // Validate but deliberately do not persist/forward this presentation-only label.
    citation: Option<String>,
}
fn official_url(url: &str, id: &str) -> bool {
    [
        "https://arxiv.org/abs/",
        "https://alphaxiv.org/abs/",
        "https://www.alphaxiv.org/abs/",
    ]
    .into_iter()
    .any(|base| url == format!("{base}{id}"))
}

/// Call immediately after a successful external tool execution, before the next sampling round.
/// Unknown/error/oversized/malformed outputs are rejected as a whole, without writes.
/// The context MUST come from the authenticated request and real executor call ID, not the model.
pub fn capture_result(
    context: ExecutionContext,
    name: &str,
    raw: &str,
) -> Result<CaptureEvent, &'static str> {
    if raw.len() > MAX_RESULT_BYTES {
        return Err("capture_result_too_large");
    }
    let (tool, papers) = match name {
        "search_papers" => {
            let r: SearchResult = serde_json::from_str(raw).map_err(|_| "invalid_search_result")?;
            if r.query.trim().is_empty()
                || r.query.len() > 512
                || r.query.chars().any(char::is_control)
                || r.count != r.results.len()
                || r.count > MAX_PAPERS
            {
                return Err("invalid_search_result");
            }
            let mut papers = Vec::new();
            for p in r.results {
                if p.excerpt.chars().count() > 1200 || !official_url(&p.url, &p.id) {
                    return Err("invalid_search_result");
                }
                papers.push(CapturedPaper {
                    title: p.title,
                    arxiv_id: p.id,
                    published_at: (!p.published.is_empty()).then_some(p.published),
                });
            }
            (PaperTool::SearchPapers, papers)
        }
        "get_paper" => {
            let r: BodyResult = serde_json::from_str(raw).map_err(|_| "invalid_body_result")?;
            let count = r.excerpt.chars().count();
            let end = r.offset.checked_add(count).ok_or("invalid_body_result")?;
            if r.source != "alphaXiv extracted full text"
                || r.results.len() != 1
                || count == 0
                || count > 12_000
                || r.offset > 500_000
                || end > r.total_chars
                || r.next_offset != (end < r.total_chars).then_some(end)
                || !official_url(&r.results[0].url, &r.id)
                || r.results[0]
                    .citation
                    .as_ref()
                    .is_some_and(|s| s.len() > 4096)
            {
                return Err("invalid_body_result");
            }
            (
                PaperTool::GetPaper,
                vec![CapturedPaper {
                    title: r.results[0].title.clone(),
                    arxiv_id: r.id,
                    published_at: None,
                }],
            )
        }
        _ => return Err("unsupported_capture_tool"),
    };
    let event = CaptureEvent {
        schema_version: 1,
        context,
        tool,
        papers,
    };
    event.validate()?;
    Ok(event)
}
