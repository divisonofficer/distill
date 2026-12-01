//! Shared metadata-only capture contract. Register this module beside chat_tools; invoke
//! capture_result after execution, not from search_receipt or final assistant text.
//! The node owns capability authentication, durable commit acknowledgment and store adaptation.
//! Delivery is completion-scoped; there is no durable producer outbox.
#[path = "../../../../custom/distill-node/src/library/chat_adapter/wire.rs"]
mod wire;
use wire::capture_result;
#[cfg(test)]
pub(super) use wire::{CaptureEvent, ExecutionContext};
#[path = "../../../../custom/distill-node/src/library/chat_adapter/bridge_wire.rs"]
mod bridge_wire;
pub(super) use bridge_wire::{BridgeCapability, BridgeOperation, exchange};

/// Await the node's durable commit before any subsequent sampling round. No final-answer
/// response/progress string is involved, so a later provider failure cannot roll back this ack.
pub(super) async fn persist_result(
    cap: &BridgeCapability,
    call_id: &str,
    name: &str,
    raw: &str,
) -> Result<(), &'static str> {
    let tool = match name {
        "search_papers" => wire::PaperTool::SearchPapers,
        "get_paper" => wire::PaperTool::GetPaper,
        _ => return Ok(()),
    };
    // The executor emits typed error JSON for failed retrievals, not successful evidence.
    if serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .is_some_and(|value| value.get("error").is_some_and(serde_json::Value::is_string))
    {
        return Ok(());
    }
    let event = capture_result(cap.execution(call_id), name, raw)?;
    exchange(
        cap,
        BridgeOperation::Register {
            tool_call_id: call_id.to_owned(),
            tool,
        },
    )
    .await?;
    exchange(cap, BridgeOperation::Capture { event }).await?;
    Ok(())
}
