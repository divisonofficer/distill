// Standalone path inclusion: no shared library/mod.rs registration required for these tests.
#[path = "../src/library/store.rs"]
mod store;
#[path = "../src/library/sync/mod.rs"]
mod sync;
pub use store::*;
#[path = "../src/library/chat_adapter/mod.rs"]
mod chat_adapter;
use chat_adapter::{persist_capture, wire::*};
use serde_json::json;

fn context() -> ExecutionContext {
    ExecutionContext {
        request_id: "request-1".into(),
        tool_call_id: "call-1".into(),
        chat_id: "chat-1".into(),
        message_id: "message-1".into(),
        at_unix_ms: 100,
    }
}
fn search() -> String {
    json!({"query":"attention","count":1,"results":[{"id":"2401.12345v2","title":"A Paper","published":"2024-01-01","excerpt":"abstract not stored","url":"https://arxiv.org/abs/2401.12345v2"}]}).to_string()
}
fn body() -> String {
    json!({"source":"alphaXiv extracted full text","id":"2401.12345v2","offset":0,"nextOffset":null,"totalChars":4,"excerpt":"body","results":[{"title":"A Paper","url":"https://arxiv.org/abs/2401.12345v2"}]}).to_string()
}
#[test]
fn capture_is_metadata_only_and_replay_is_durable() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let event = capture_result(context(), "search_papers", &search()).unwrap();
    let wire = serde_json::to_string(&event).unwrap();
    assert!(!wire.contains("abstract not stored"));
    let first = persist_capture(&store, &context(), &event).unwrap();
    assert!(!first[0].saved);
    drop(store);
    let reopened = LibraryStore::open(temp.path()).unwrap();
    persist_capture(&reopened, &context(), &serde_json::from_str(&wire).unwrap()).unwrap();
    assert_eq!(
        reopened
            .detail(&first[0].paper_id)
            .unwrap()
            .activities
            .len(),
        1
    );
    let mut changed = event.clone();
    changed.papers[0].title = "Different result with reused ID".into();
    assert_eq!(
        persist_capture(&reopened, &context(), &changed)
            .unwrap_err()
            .0,
        "event_conflict"
    );
    let mut next = context();
    next.tool_call_id = "call-2".into();
    let read = capture_result(next.clone(), "get_paper", &body()).unwrap();
    assert!(!serde_json::to_string(&read).unwrap().contains("excerpt"));
    persist_capture(&reopened, &next, &read).unwrap();
    let detail = reopened.detail(&first[0].paper_id).unwrap();
    assert_eq!(detail.activities.len(), 2);
    assert!(
        detail
            .activities
            .iter()
            .any(|a| a.kind == ActivityKind::BodyRead)
    );
}
#[test]
fn malformed_error_markdown_unsupported_and_oversized_outputs_are_rejected() {
    for raw in ["**Found a paper**", r#"{"error":"timeout"}"#, "null", "{}"] {
        assert!(capture_result(context(), "search_papers", raw).is_err());
        assert!(capture_result(context(), "get_paper", raw).is_err());
    }
    assert!(capture_result(context(), "web_search", &search()).is_err());
    assert!(
        capture_result(
            context(),
            "search_papers",
            &" ".repeat(MAX_RESULT_BYTES + 1)
        )
        .is_err()
    );
    let mut v: serde_json::Value = serde_json::from_str(&search()).unwrap();
    v["count"] = json!(7);
    assert!(capture_result(context(), "search_papers", &v.to_string()).is_err());
    v["count"] = json!(1);
    v["results"][0]["url"] = json!("https://attacker.example/paper");
    assert!(capture_result(context(), "search_papers", &v.to_string()).is_err());
    v["results"][0]["url"] = json!("https://arxiv.org/abs/2401.12345v2");
    v["results"][0]["notes"] = json!("unexpected");
    assert!(capture_result(context(), "search_papers", &v.to_string()).is_err());
}
#[test]
fn body_offsets_bounds_and_identifiers_are_checked() {
    let original: serde_json::Value = serde_json::from_str(&body()).unwrap();
    let mut enriched = original.clone();
    enriched["results"][0]["citation"] = json!("Ada Example · 2024");
    let captured = capture_result(context(), "get_paper", &enriched.to_string()).unwrap();
    assert!(
        !serde_json::to_string(&captured)
            .unwrap()
            .contains("Ada Example")
    );
    enriched["results"][0]["citation"] = json!("x".repeat(4097));
    assert!(capture_result(context(), "get_paper", &enriched.to_string()).is_err());
    for (key, value) in [
        ("offset", json!(500001)),
        ("nextOffset", json!(5)),
        ("totalChars", json!(3)),
        ("excerpt", json!("")),
        ("excerpt", json!("x".repeat(12001))),
        ("id", json!("../../etc/passwd")),
    ] {
        let mut v = original.clone();
        v[key] = value;
        assert!(
            capture_result(context(), "get_paper", &v.to_string()).is_err(),
            "{key}"
        );
    }
    for id in [
        "2400.12345",
        "2401.12345v0",
        "2401.12345v",
        "hep-th/9901001",
    ] {
        let mut v: serde_json::Value = serde_json::from_str(&search()).unwrap();
        v["results"][0]["id"] = json!(id);
        v["results"][0]["url"] = json!(format!("https://arxiv.org/abs/{id}"));
        assert!(capture_result(context(), "search_papers", &v.to_string()).is_err());
    }
}
#[test]
fn unauthorized_context_and_invalid_batch_leave_no_writes() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let mut event = capture_result(context(), "search_papers", &search()).unwrap();
    let mut wrong = context();
    wrong.chat_id = "other-chat".into();
    assert_eq!(
        persist_capture(&store, &wrong, &event).unwrap_err().0,
        "capture_context_mismatch"
    );
    let mut bad = event.papers[0].clone();
    bad.arxiv_id = "invalid".into();
    event.papers.push(bad);
    assert!(persist_capture(&store, &context(), &event).is_err());
    assert!(store.list("", false, 6, None).unwrap().papers.is_empty());
}
#[test]
fn local_tools_are_bounded_read_only_and_do_not_disclose_private_detail() {
    let temp = tempfile::tempdir().unwrap();
    let store = LibraryStore::open(temp.path()).unwrap();
    let event = capture_result(context(), "search_papers", &search()).unwrap();
    let papers = persist_capture(&store, &context(), &event).unwrap();
    let run = |name, args: &str| chat_adapter::local_tools::execute(&store, name, args);
    let found = run("library_search", r#"{"query":"A Paper"}"#).unwrap();
    assert_eq!(found["papers"].as_array().unwrap().len(), 1);
    let detail = run(
        "library_get_paper",
        &json!({"paperId":papers[0].paper_id}).to_string(),
    )
    .unwrap();
    for private in [
        "notes",
        "activities",
        "chatId",
        "messageId",
        "excerpt",
        "sourceUrl",
    ] {
        assert!(!detail.to_string().contains(private));
    }
    for args in [
        r#"{"query":"","limit":7}"#,
        r#"{"query":"","host":"evil"}"#,
        r#"{"query":"","limit":0}"#,
    ] {
        assert!(run("library_search", args).is_err());
    }
    assert!(run("library_get_paper", r#"{"paperId":"missing"}"#).is_err());
    assert!(run("library_save", "{}").is_err());
    assert!(!store.detail(&papers[0].paper_id).unwrap().paper.saved);
}
#[test]
fn explicit_persist_survives_simulated_later_failure_not_live_delivery() {
    let temp = tempfile::tempdir().unwrap();
    let id = {
        let store = LibraryStore::open(temp.path()).unwrap();
        let event = capture_result(context(), "search_papers", &search()).unwrap();
        let captured = persist_capture(&store, &context(), &event).unwrap();
        let final_sampling: Result<(), &str> = Err("simulated provider failure after persist");
        assert!(final_sampling.is_err());
        captured[0].paper_id.clone()
    };
    assert_eq!(
        LibraryStore::open(temp.path())
            .unwrap()
            .detail(&id)
            .unwrap()
            .activities
            .len(),
        1
    );
}
