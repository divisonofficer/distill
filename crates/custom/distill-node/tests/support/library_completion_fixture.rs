//! Standalone offline fixture: compiled against cached workspace artifacts by the documented
//! rustc command, not an auto-discovered Cargo target (no new cross-crate dependencies).
#[path = "../../src/library/store.rs"]
mod store;
#[path = "../../src/library/sync/mod.rs"]
mod sync;
pub use store::*;
#[path = "../../src/library/chat_adapter/mod.rs"]
mod chat_adapter;
#[path = "../../../../codegen/distill-shell/src/extensions/chat_completion_loop.rs"]
mod chat_completion_loop;
#[path = "../../../../codegen/distill-shell/src/extensions/chat_tools.rs"]
mod chat_tools;
#[path = "../../../../codegen/distill-shell/src/extensions/library_capture.rs"]
mod library_capture;
#[path = "../../../../codegen/distill-shell/src/extensions/library_tools.rs"]
mod library_tools;
mod sampling {
    pub use distill_sampler::SamplingClient;
}
use serde_json::{Value, json};
use std::io::{Read, Write};

fn accept_fixture(listener: &std::net::TcpListener) -> std::net::TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                // macOS accepted sockets inherit the listener's nonblocking mode.
                socket.set_nonblocking(false).unwrap();
                return socket;
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            Err(e) => panic!("expected provider round did not arrive: {e}"),
        }
    }
}

fn read_request(socket: &mut std::net::TcpStream) -> Value {
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut byte = [0];
    while !bytes.ends_with(b"\r\n\r\n") {
        socket.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
        assert!(bytes.len() < 16384);
    }
    let headers = String::from_utf8(bytes).unwrap();
    let len: usize = headers
        .lines()
        .find_map(|line| {
            line.to_lowercase()
                .strip_prefix("content-length:")
                .map(|s| s.trim().parse().unwrap())
        })
        .unwrap();
    let mut bytes = vec![0; len];
    socket.read_exact(&mut bytes).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
fn tool_response(name: &str, args: Value, call: &str) -> String {
    let start = json!({"id":"mock-chat","object":"chat.completion.chunk","created":1234567890,"model":"fixture-model","choices":[{"index":0,"delta":{"role":"assistant","content":null,"tool_calls":[{"index":0,"id":call,"type":"function","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":null}]});
    let finish = json!({"id":"mock-chat","object":"chat.completion.chunk","created":1234567890,"model":"fixture-model","choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}});
    format!("data: {start}\n\ndata: {finish}\n\ndata: [DONE]\n\n")
}
fn respond(socket: &mut std::net::TcpStream, status: &str, content_type: &str, body: &str) {
    write!(socket,"HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
}
fn main() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let store = LibraryStore::open(temp.path().join("library")).unwrap();
        let bridge = chat_adapter::bridge::LocalBridge::start(store.clone(), chat_adapter::wire::ExecutionContext {
            request_id:"owned-request".into(), tool_call_id:"pending".into(), chat_id:"owned-chat".into(), message_id:"owned-user-message".into(), at_unix_ms:123,
        }).await.unwrap();
        let cap: library_capture::BridgeCapability = serde_json::from_value(serde_json::to_value(&bridge.capability).unwrap()).unwrap();
        let token = cap.token.clone();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,0)).unwrap();
        let url = format!("http://{}/v1",listener.local_addr().unwrap());
        let observed = store.clone();
        let provider = std::thread::spawn(move || {
            for round in 0..4 {
                let mut socket = accept_fixture(&listener); let request = read_request(&mut socket);
                eprintln!("fixture provider round {round} received");
                assert!(!request.to_string().contains(&token), "capability leaked to provider");
                assert!(!request.to_string().contains("libraryBridge"));
                if round == 0 {
                    let names: Vec<_> = request["tools"].as_array().unwrap().iter().filter_map(|t|t["function"]["name"].as_str()).collect();
                    assert!(names.contains(&"library_search") && names.contains(&"library_get_paper"));
                    respond(&mut socket,"200 OK","text/event-stream",&tool_response("search_papers",json!({"query":"fixture"}),"external-call"));
                } else {
                    // The actual next provider request cannot arrive until the production bridge
                    // has durably acknowledged capture from the real external-tool executor.
                    let paper = observed.list("Fixture",false,6,None).unwrap().papers.remove(0);
                    let detail = observed.detail(&paper.paper_id).unwrap();
                    assert_eq!(detail.activities[0].chat_id.as_deref(),Some("owned-chat"));
                    assert_eq!(detail.activities[0].message_id.as_deref(),Some("owned-user-message"));
                    if round == 1 {
                        respond(&mut socket,"200 OK","text/event-stream",&tool_response("library_search",json!({"query":"Fixture"}),"local-call"));
                    } else {
                        let tool = request["messages"].as_array().unwrap().iter().rev().find(|m|m["role"]=="tool").unwrap();
                        let metadata: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
                        assert!(!metadata.to_string().contains("activities"));
                        if round == 2 {
                            assert_eq!(metadata["papers"][0]["paperId"],paper.paper_id);
                            respond(&mut socket,"200 OK","text/event-stream",&tool_response("library_get_paper",json!({"paperId":paper.paper_id}),"local-get-call"));
                        } else {
                            assert_eq!(metadata["paper"]["paperId"],paper.paper_id);
                            respond(&mut socket,"400 Bad Request","application/json",r#"{"error":{"message":"deterministic-final-provider-failure"}}"#);
                        }
                    }
                }
            }
        });
        let bin = temp.path().join("fixture-orx");
        std::fs::write(&bin, "#!/bin/sh\nprintf '%s' '[{\"id\":\"2401.12345\",\"title\":\"Fixture Paper\",\"published\":\"2024-01-01\",\"abstract\":\"fixture abstract\"}]'\n").unwrap();
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&bin,std::fs::Permissions::from_mode(0o700)).unwrap(); }
        let client = distill_sampler::SamplingClient::new(distill_sampler::SamplerConfig {
            base_url:url, api_key:Some("fixture-api-key".into()), model:"fixture-model".into(), api_backend:distill_sampler::ApiBackend::ChatCompletions,
            ..Default::default()
        }).unwrap();
        let request = distill_sampling_types::ConversationRequest { items:vec![distill_sampling_types::ConversationItem::user("Find the fixture paper and check local metadata")], model:Some("fixture-model".into()), ..Default::default() };
        let failure = chat_completion_loop::run(client,request,Some(chat_tools::ChatTools::configured(Some(bin.clone().into_os_string()),None)),None,Some(cap),None,None).await.unwrap_err();
        assert!(!format!("{failure:?}").contains(&bridge.capability.token));
        assert!(!format!("{failure:?}").contains("deterministic-final-provider-failure"));
        eprintln!("fixture loop returned: {failure:?}");
        provider.join().unwrap(); drop(bridge); drop(store);
        let reopened = LibraryStore::open(temp.path().join("library")).unwrap();
        let paper = reopened.list("Fixture",false,6,None).unwrap().papers.remove(0);
        assert_eq!(reopened.detail(&paper.paper_id).unwrap().activities.len(),1);
        // No capability means no library specs and no model-host fallback, even when a
        // provider hallucinates a local read tool call. This is the peer/account-only slice.
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,0)).unwrap();
        let url = format!("http://{}/v1",listener.local_addr().unwrap());
        let no_cap_provider = std::thread::spawn(move || {
            let mut socket = accept_fixture(&listener); let request = read_request(&mut socket);
            assert!(!request["tools"].to_string().contains("library_search"));
            respond(&mut socket,"200 OK","text/event-stream",&tool_response("library_search",json!({"query":"Fixture"}),"no-cap-call"));
        });
        let client = distill_sampler::SamplingClient::new(distill_sampler::SamplerConfig { base_url:url, api_key:Some("fixture-api-key".into()), model:"fixture-model".into(), api_backend:distill_sampler::ApiBackend::ChatCompletions, ..Default::default() }).unwrap();
        let request = distill_sampling_types::ConversationRequest { items:vec![distill_sampling_types::ConversationItem::user("query")], model:Some("fixture-model".into()), ..Default::default() };
        let failure = chat_completion_loop::run(client,request,Some(chat_tools::ChatTools::configured(Some(bin.into_os_string()),None)),None,None,None,None).await.unwrap_err();
        assert!(format!("{failure:?}").contains("local library is unavailable"));
        no_cap_provider.join().unwrap();
        assert_eq!(reopened.detail(&paper.paper_id).unwrap().activities.len(),1);
        println!("PASS: actual sampling/tool loop, external CLI, authenticated bridge, durable pre-next-round capture, local library read, sanitized final provider failure, reopen persistence");
    });
}
