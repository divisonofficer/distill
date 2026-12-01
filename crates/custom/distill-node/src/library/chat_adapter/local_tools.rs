//! Same-host, read-only model tool implementation. The authenticated node chooses the store;
//! no path/owner/host parameter exists. These tools expose metadata, never notes or chat text.
use super::super::{LibraryError, LibraryStore, PaperSummary};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Search {
    query: String,
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    saved_only: bool,
    cursor: Option<String>,
}
fn default_limit() -> usize {
    6
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Get {
    paper_id: String,
}
fn text(s: &str, limit: usize) -> String {
    s.chars().take(limit).collect()
}
fn metadata(p: PaperSummary) -> Value {
    json!({
        "paperId": p.paper_id, "title": text(&p.title, 512),
        "authors": p.authors.iter().take(20).map(|s| text(s, 100)).collect::<Vec<_>>(),
        "arxivId": p.arxiv_id, "doi": p.doi, "saved": p.saved,
        "publishedAt": p.published_at.map(|s| text(&s, 64)),
        "venue": p.venue.map(|s| text(&s, 256)),
    })
}
/// Invoke only after account authorization on this node. Do not forward the underlying
/// `PaperDetail`, which includes private notes and related-chat IDs, to the sampling provider.
/// Returns at most six bounded metadata projections; no writes or body/PDF retrieval occur.
pub fn execute(store: &LibraryStore, name: &str, arguments: &str) -> Result<Value, LibraryError> {
    if arguments.len() > 8192 {
        return Err(LibraryError("invalid_library_arguments"));
    }
    match name {
        "library_search" => {
            let args: Search = serde_json::from_str(arguments)
                .map_err(|_| LibraryError("invalid_library_arguments"))?;
            if args.query.len() > 512
                || args.query.chars().any(char::is_control)
                || !(1..=6).contains(&args.limit)
                || args
                    .cursor
                    .as_ref()
                    .is_some_and(|s| s.len() > 512 || s.chars().any(char::is_control))
            {
                return Err(LibraryError("invalid_library_arguments"));
            }
            let page = store.list(
                &args.query,
                args.saved_only,
                args.limit,
                args.cursor.as_deref(),
            )?;
            Ok(
                json!({"papers": page.papers.into_iter().map(metadata).collect::<Vec<_>>(), "nextCursor": page.next_cursor}),
            )
        }
        "library_get_paper" => {
            let args: Get = serde_json::from_str(arguments)
                .map_err(|_| LibraryError("invalid_library_arguments"))?;
            if args.paper_id.trim().is_empty()
                || args.paper_id.len() > 512
                || args.paper_id.chars().any(char::is_control)
            {
                return Err(LibraryError("invalid_library_arguments"));
            }
            Ok(json!({"paper": metadata(store.detail(&args.paper_id)?.paper)}))
        }
        _ => Err(LibraryError("unknown_library_tool")),
    }
}
