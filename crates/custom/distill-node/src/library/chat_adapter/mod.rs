//! Internal trusted-tool adapter; not an HTTP route and not a model-write API.
pub mod bridge;
pub mod bridge_wire;
pub mod wire;
use super::{ActivityKind, LibraryError, LibraryStore, PaperSummary, ToolPaper, ValidatedActivity};
use wire::{CaptureEvent, ExecutionContext, PaperTool};

/// The caller must first authorize the owner/chat and the still-valid request (including peer
/// delegation), then supply the original registered execution context. Never take `expected`
/// from the incoming event. Stable contexts and call IDs must survive retries/restarts.
/// Validation is all-or-nothing; storage is per-paper, so a storage error may leave a prefix.
/// Retry the exact event to finish that prefix idempotently; never regenerate its timestamp.
pub fn persist_capture(
    store: &LibraryStore,
    expected: &ExecutionContext,
    event: &CaptureEvent,
) -> Result<Vec<PaperSummary>, LibraryError> {
    event.validate().map_err(LibraryError)?;
    if &event.context != expected {
        return Err(LibraryError("capture_context_mismatch"));
    }
    let mut activities = Vec::new();
    for (index, paper) in event.papers.iter().enumerate() {
        // JSON tuple encoding avoids ambiguous separator concatenations. Hashing bounds IDs and
        // avoids leaking request identifiers. No timestamps or content in the idempotency key:
        // replaying a changed event produces the store's explicit event_conflict, not a new row.
        let key = serde_json::to_vec(&(
            "library-tool-v1",
            &expected.request_id,
            &expected.chat_id,
            &expected.message_id,
            &expected.tool_call_id,
            index,
        ))
        .map_err(|_| LibraryError("invalid_capture_event"))?;
        let hash = ring::digest::digest(&ring::digest::SHA256, &key);
        let event_id = format!(
            "tool_{}",
            hash.as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        activities.push(ValidatedActivity::new(
            event_id,
            ToolPaper {
                title: paper.title.clone(),
                authors: vec![],
                arxiv_id: Some(paper.arxiv_id.clone()),
                doi: None,
                published_at: paper.published_at.clone(),
                venue: None,
                source_url: Some(format!("https://arxiv.org/abs/{}", paper.arxiv_id)),
            },
            match event.tool {
                PaperTool::SearchPapers => ActivityKind::Discovered,
                PaperTool::GetPaper => ActivityKind::BodyRead,
            },
            Some(expected.chat_id.clone()),
            Some(expected.message_id.clone()),
            expected.at_unix_ms,
        )?);
    }
    activities
        .into_iter()
        .map(|activity| store.capture_activity(activity))
        .collect()
}

pub mod local_tools;
