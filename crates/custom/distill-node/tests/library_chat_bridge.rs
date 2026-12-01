//! Focused production bridge/client tests without account credentials or external requests.
#[path = "../src/library/store.rs"]
mod store;
#[path = "../src/library/sync/mod.rs"]
mod sync;
pub use store::*;
#[path = "../src/library/chat_adapter/mod.rs"]
mod chat_adapter;
#[path = "../../../codegen/distill-shell/src/extensions/library_capture.rs"]
mod shell_capture;
use chat_adapter::{bridge::LocalBridge, bridge_wire::*, wire::*};
use serde_json::json;

fn context() -> ExecutionContext {
    ExecutionContext {
        request_id: "local-request".into(),
        tool_call_id: "pending".into(),
        chat_id: "owner-chat".into(),
        message_id: "owner-user-message".into(),
        at_unix_ms: 42,
    }
}
fn result() -> String {
    json!({"query":"fixture","count":1,"results":[{"id":"2401.12345","title":"Fixture Paper","published":"2024-01-01","excerpt":"abstract","url":"https://arxiv.org/abs/2401.12345"}]}).to_string()
}
fn run(future: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
#[test]
fn real_shell_capture_ack_precedes_next_round_and_survives_bridge_close() {
    run(async {
        let tmp = tempfile::tempdir().unwrap();
        let store = LibraryStore::open(tmp.path()).unwrap();
        let bridge = LocalBridge::start(store.clone(), context()).await.unwrap();
        // Crossing JSON here proves that independently included shell/node wire modules interoperate.
        let cap: shell_capture::BridgeCapability =
            serde_json::from_value(serde_json::to_value(&bridge.capability).unwrap()).unwrap();
        shell_capture::persist_result(&cap, "call-a", "search_papers", &result())
            .await
            .unwrap();
        // This observation stands at the next-sampling boundary, before any final response exists.
        let paper = LibraryStore::open(tmp.path())
            .unwrap()
            .list("Fixture", false, 6, None)
            .unwrap()
            .papers
            .remove(0);
        let detail = store.detail(&paper.paper_id).unwrap();
        assert_eq!(detail.activities[0].chat_id.as_deref(), Some("owner-chat"));
        assert_eq!(
            detail.activities[0].message_id.as_deref(),
            Some("owner-user-message")
        );
        shell_capture::persist_result(&cap, "call-a", "search_papers", &result())
            .await
            .unwrap();
        assert_eq!(store.detail(&paper.paper_id).unwrap().activities.len(), 1);
        let read = exchange(
            &bridge.capability,
            BridgeOperation::Read {
                name: "library_search".into(),
                arguments: r#"{"query":"Fixture"}"#.into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(read["papers"][0]["paperId"], paper.paper_id);
        let serialized = read.to_string();
        for secret in [&cap.token, "owner-chat", "owner-user-message", "abstract"] {
            assert!(!serialized.contains(secret));
        }
        drop(bridge);
        tokio::task::yield_now().await;
        assert!(
            exchange(
                &serde_json::from_value(serde_json::to_value(&cap).unwrap()).unwrap(),
                BridgeOperation::Read {
                    name: "library_search".into(),
                    arguments: r#"{"query":""}"#.into()
                }
            )
            .await
            .is_err()
        );
        assert_eq!(
            LibraryStore::open(tmp.path())
                .unwrap()
                .detail(&paper.paper_id)
                .unwrap()
                .activities
                .len(),
            1
        );
    });
}
#[test]
fn capability_registration_context_and_tool_are_enforced() {
    run(async {
        let tmp = tempfile::tempdir().unwrap();
        let store = LibraryStore::open(tmp.path()).unwrap();
        let bridge = LocalBridge::start(store.clone(), context()).await.unwrap();
        let read = || BridgeOperation::Read {
            name: "library_search".into(),
            arguments: r#"{"query":""}"#.into(),
        };
        let mut wrong = bridge.capability.clone();
        wrong.token = "0".repeat(64);
        assert!(exchange(&wrong, read()).await.is_err());
        let event = capture_result(
            bridge.capability.execution("call-a"),
            "search_papers",
            &result(),
        )
        .unwrap();
        assert!(
            exchange(
                &bridge.capability,
                BridgeOperation::Capture {
                    event: event.clone()
                }
            )
            .await
            .is_err()
        );
        exchange(
            &bridge.capability,
            BridgeOperation::Register {
                tool_call_id: "call-a".into(),
                tool: PaperTool::GetPaper,
            },
        )
        .await
        .unwrap();
        assert!(
            exchange(
                &bridge.capability,
                BridgeOperation::Capture {
                    event: event.clone()
                }
            )
            .await
            .is_err()
        );
        assert!(
            exchange(
                &bridge.capability,
                BridgeOperation::Register {
                    tool_call_id: "call-a".into(),
                    tool: PaperTool::SearchPapers
                }
            )
            .await
            .is_err()
        );
        exchange(
            &bridge.capability,
            BridgeOperation::Register {
                tool_call_id: "call-b".into(),
                tool: PaperTool::SearchPapers,
            },
        )
        .await
        .unwrap();
        let mut event = event;
        event.context.tool_call_id = "call-b".into();
        event.context.chat_id = "different-owner-chat".into();
        assert!(
            exchange(&bridge.capability, BridgeOperation::Capture { event })
                .await
                .is_err()
        );
        assert!(store.list("", false, 6, None).unwrap().papers.is_empty());
    });
}
#[test]
fn account_or_peer_execution_without_local_provenance_gets_no_host_capability() {
    run(async {
        let tmp = tempfile::tempdir().unwrap();
        let model_host_store = LibraryStore::open(tmp.path()).unwrap();
        // The account-only/peer entrypoint passes None even if this node has a library.
        assert!(
            LocalBridge::for_local_completion(
                Some(model_host_store.clone()),
                None,
                "peer-request".into()
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            LocalBridge::for_local_completion(
                None,
                Some(("local-chat".into(), "local-user".into())),
                "request".into()
            )
            .await
            .unwrap()
            .is_none()
        );
        let local = LocalBridge::for_local_completion(
            Some(model_host_store),
            Some(("local-chat".into(), "local-user".into())),
            "local-request".into(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(local.capability.context.chat_id, "local-chat");
        assert_eq!(local.capability.context.message_id, "local-user");
    });
}

#[test]
fn malformed_frame_and_read_budget_are_bounded() {
    run(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let tmp = tempfile::tempdir().unwrap();
        let bridge = LocalBridge::start(LibraryStore::open(tmp.path()).unwrap(), context())
            .await
            .unwrap();
        let mut socket =
            tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, bridge.capability.port))
                .await
                .unwrap();
        socket
            .write_u32((MAX_BRIDGE_REQUEST + 1) as u32)
            .await
            .unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(1), socket.read_u32())
                .await
                .unwrap()
                .is_err()
        );
        for _ in 0..16 {
            exchange(
                &bridge.capability,
                BridgeOperation::Read {
                    name: "library_search".into(),
                    arguments: r#"{"query":""}"#.into(),
                },
            )
            .await
            .unwrap();
        }
        assert!(
            exchange(
                &bridge.capability,
                BridgeOperation::Read {
                    name: "library_search".into(),
                    arguments: r#"{"query":""}"#.into()
                }
            )
            .await
            .is_err()
        );
    });
}
