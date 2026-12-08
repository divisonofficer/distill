//! A completion-scoped loopback capability, not a public web route or general library server.
use super::bridge_wire::*;
use super::wire::{ExecutionContext, PaperTool};
use super::{local_tools, persist_capture, LibraryError, LibraryStore};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Extra read-only tools served on the same loopback bridge, supplied by the node. `run` gets
/// `(chat_id, tool name, arguments)` and must report model-caused problems inside its JSON result.
#[derive(Clone)]
pub struct ExtraReader {
    pub handles: fn(&str) -> bool,
    pub run: Arc<dyn Fn(&str, &str, &str) -> Value + Send + Sync>,
}

pub struct LocalBridge {
    pub capability: BridgeCapability,
    active: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for LocalBridge {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        self.task.abort();
    }
}
impl LocalBridge {
    /// A configured model-host store alone never grants library access. Only the locally-owned
    /// completion entrypoint supplies provenance; peer/account-only calls pass None.
    pub async fn for_local_completion(
        store: Option<LibraryStore>,
        provenance: Option<(String, String)>,
        request_id: String,
    ) -> Result<Option<Self>, LibraryError> {
        Self::for_local_completion_with_reader(store, provenance, request_id, None).await
    }

    /// Like `for_local_completion`, plus read-only tools the node serves for this one completion.
    pub async fn for_local_completion_with_reader(
        store: Option<LibraryStore>,
        provenance: Option<(String, String)>,
        request_id: String,
        extra: Option<ExtraReader>,
    ) -> Result<Option<Self>, LibraryError> {
        let (Some(store), Some((chat_id, message_id))) = (store, provenance) else {
            return Ok(None);
        };
        let at_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| LibraryError("library_bridge_unavailable"))?
            .as_millis()
            .try_into()
            .map_err(|_| LibraryError("library_bridge_unavailable"))?;
        Self::start_with_reader(
            store,
            ExecutionContext {
                request_id,
                tool_call_id: "pending".into(),
                chat_id,
                message_id,
                at_unix_ms,
            },
            extra,
        )
        .await
        .map(Some)
    }

    /// Only call for an authenticated, locally-owned chat and LOCAL account execution.
    /// Peer completions must never construct this bridge on their model-host node.
    pub async fn start(
        store: LibraryStore,
        context: ExecutionContext,
    ) -> Result<Self, LibraryError> {
        Self::start_with_reader(store, context, None).await
    }

    pub async fn start_with_reader(
        store: LibraryStore,
        context: ExecutionContext,
        extra: Option<ExtraReader>,
    ) -> Result<Self, LibraryError> {
        use ring::rand::SecureRandom as _;
        let mut secret = [0u8; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut secret)
            .map_err(|_| LibraryError("library_bridge_unavailable"))?;
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| LibraryError("library_bridge_unavailable"))?;
        let capability = BridgeCapability {
            port: listener
                .local_addr()
                .map_err(|_| LibraryError("library_bridge_unavailable"))?
                .port(),
            token: secret.iter().map(|b| format!("{b:02x}")).collect(),
            context,
        };
        capability.validate().map_err(LibraryError)?;
        let active = Arc::new(AtomicBool::new(true));
        let live = active.clone();
        let cap = capability.clone();
        let task = tokio::spawn(async move {
            let mut registered = BTreeMap::<String, PaperTool>::new();
            let expires = tokio::time::Instant::now() + Duration::from_secs(300);
            // Serial requests and finite lifetime bound concurrent work; malformed unauthenticated
            // sockets cannot retain a connection for longer than two seconds.
            let mut read_count = 0;
            loop {
                let Ok(Ok((mut stream, _))) =
                    tokio::time::timeout_at(expires, listener.accept()).await
                else {
                    break;
                };
                let request = tokio::time::timeout(Duration::from_secs(2), async {
                    let size = stream.read_u32().await.ok()? as usize;
                    if size > MAX_BRIDGE_REQUEST {
                        return None;
                    }
                    let mut bytes = vec![0; size];
                    stream.read_exact(&mut bytes).await.ok()?;
                    serde_json::from_slice::<BridgeRequest>(&bytes).ok()
                })
                .await
                .ok()
                .flatten();
                let Some(request) = request else {
                    continue;
                };
                let authorized = request.token.len() == cap.token.len()
                    && request
                        .token
                        .bytes()
                        .zip(cap.token.bytes())
                        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                        == 0;
                if !authorized
                    || !live.load(Ordering::Acquire)
                    || tokio::time::Instant::now() >= expires
                {
                    continue;
                }
                let result: Result<Value, LibraryError> = match request.operation {
                    BridgeOperation::Register { tool_call_id, tool } => {
                        let context = cap.execution(&tool_call_id);
                        let check = super::wire::CaptureEvent {
                            schema_version: 1,
                            context,
                            tool: PaperTool::SearchPapers,
                            papers: vec![],
                        }
                        .validate();
                        if check.is_err()
                            || (registered.len() >= 16 && !registered.contains_key(&tool_call_id))
                        {
                            Err(LibraryError("invalid_tool_registration"))
                        } else if registered
                            .get(&tool_call_id)
                            .is_some_and(|old| old != &tool)
                        {
                            Err(LibraryError("tool_registration_conflict"))
                        } else {
                            registered.insert(tool_call_id, tool);
                            Ok(json!({"registered":true}))
                        }
                    }
                    BridgeOperation::Capture { event } => {
                        if registered.get(&event.context.tool_call_id) != Some(&event.tool) {
                            Err(LibraryError("unregistered_library_tool"))
                        } else {
                            let store = store.clone();
                            let expected = cap.execution(&event.context.tool_call_id);
                            // Durable store commit completes before the acknowledgment is returned.
                            tokio::task::spawn_blocking(move || {
                                persist_capture(&store, &expected, &event)
                                    .map(|papers| json!({"captured":papers.len()}))
                            })
                            .await
                            .unwrap_or(Err(LibraryError("library_unavailable")))
                        }
                    }
                    BridgeOperation::Read { name, arguments } => {
                        read_count += 1;
                        if read_count > 32 {
                            Err(LibraryError("library_tool_budget"))
                        } else if let Some(reader) = extra.clone().filter(|reader| (reader.handles)(&name)) {
                            // Extra tools report model-caused problems as `{"error": ..}` results,
                            // never as bridge failures, so one wrong id cannot abort the answer.
                            let chat_id = cap.context.chat_id.clone();
                            tokio::task::spawn_blocking(move || {
                                Ok((reader.run)(&chat_id, &name, &arguments))
                            })
                            .await
                            .unwrap_or(Err(LibraryError("library_unavailable")))
                        } else {
                            let store = store.clone();
                            tokio::task::spawn_blocking(move || {
                                local_tools::execute(&store, &name, &arguments)
                            })
                            .await
                            .unwrap_or(Err(LibraryError("library_unavailable")))
                        }
                    }
                };
                let response = match result {
                    Ok(result) => BridgeResponse {
                        result: Some(result),
                        error: None,
                    },
                    Err(error) => BridgeResponse {
                        result: None,
                        error: Some(error.0.into()),
                    },
                };
                if let Ok(bytes) = serde_json::to_vec(&response) {
                    if bytes.len() <= MAX_BRIDGE_RESPONSE {
                        let _ = tokio::time::timeout(Duration::from_secs(2), async {
                            stream.write_u32(bytes.len() as u32).await?;
                            stream.write_all(&bytes).await
                        })
                        .await;
                    }
                }
            }
        });
        Ok(Self {
            capability,
            active,
            task,
        })
    }
}
