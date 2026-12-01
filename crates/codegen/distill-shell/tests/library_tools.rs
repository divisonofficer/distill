//! Isolated contract tests, independent of extension registration.
#[path = "../src/extensions/library_capture.rs"]
mod library_capture;
#[path = "../src/extensions/library_tools.rs"]
mod library_tools;

#[test]
fn specs_are_read_only_and_bounded() {
    let specs = library_tools::specs();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].name.as_str(), "library_search");
    assert_eq!(specs[1].name.as_str(), "library_get_paper");
    assert_eq!(specs[0].parameters["properties"]["limit"]["maximum"], 6);
    for spec in specs {
        assert_eq!(spec.parameters["additionalProperties"], false);
        assert!(spec.parameters["properties"].get("ownerId").is_none());
        assert!(spec.parameters["properties"].get("host").is_none());
    }
}
#[test]
fn executor_wire_projection_does_not_forward_body() {
    let context = library_capture::ExecutionContext {
        request_id: "req".into(),
        tool_call_id: "call".into(),
        chat_id: "chat".into(),
        message_id: "msg".into(),
        at_unix_ms: 1,
    };
    let event: library_capture::CaptureEvent = library_capture::capture_result(context, "get_paper",
        r#"{"source":"alphaXiv extracted full text","id":"2401.12345","offset":0,"nextOffset":null,"totalChars":12,"excerpt":"private body","results":[{"title":"A Paper","url":"https://arxiv.org/abs/2401.12345"}]}"#).unwrap();
    let wire = serde_json::to_string(&event).unwrap();
    assert!(!wire.contains("private body"));
    assert!(!wire.contains("excerpt"));
}
