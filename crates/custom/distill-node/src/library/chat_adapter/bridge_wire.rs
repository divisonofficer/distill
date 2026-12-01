//! Authenticated, same-machine per-completion RPC; never include this capability in model input.
use super::wire::{CaptureEvent, ExecutionContext, PaperTool};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const MAX_BRIDGE_REQUEST: usize = 32 * 1024;
pub const MAX_BRIDGE_RESPONSE: usize = 128 * 1024;
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BridgeCapability {
    pub port: u16,
    pub token: String,
    /// The node allocates this context; toolCallId is the literal "pending" until registration.
    pub context: ExecutionContext,
}
impl BridgeCapability {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.port == 0
            || self.token.len() != 64
            || !self.token.bytes().all(|b| b.is_ascii_hexdigit())
            || self.context.tool_call_id != "pending"
        {
            return Err("invalid_library_bridge");
        }
        CaptureEvent {
            schema_version: 1,
            context: self.context.clone(),
            tool: PaperTool::SearchPapers,
            papers: vec![],
        }
        .validate()
    }
    pub fn execution(&self, tool_call_id: &str) -> ExecutionContext {
        let mut context = self.context.clone();
        context.tool_call_id = tool_call_id.to_owned();
        context
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum BridgeOperation {
    Register {
        tool_call_id: String,
        tool: PaperTool,
    },
    Capture {
        event: CaptureEvent,
    },
    Read {
        name: String,
        arguments: String,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeRequest {
    pub token: String,
    pub operation: BridgeOperation,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeResponse {
    pub result: Option<Value>,
    pub error: Option<String>,
}

/// Length framing bounds allocations before JSON parsing. The destination is always IPv4
/// loopback, never an arbitrary URL/socket path; no redirects or system proxy are involved.
pub async fn exchange(
    cap: &BridgeCapability,
    operation: BridgeOperation,
) -> Result<Value, &'static str> {
    cap.validate()?;
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let request = serde_json::to_vec(&BridgeRequest {
            token: cap.token.clone(),
            operation,
        })
        .map_err(|_| "library_bridge_encoding")?;
        if request.len() > MAX_BRIDGE_REQUEST {
            return Err("library_bridge_request_too_large");
        }
        let mut stream = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, cap.port))
            .await
            .map_err(|_| "library_bridge_unavailable")?;
        stream
            .write_u32(request.len() as u32)
            .await
            .map_err(|_| "library_bridge_unavailable")?;
        stream
            .write_all(&request)
            .await
            .map_err(|_| "library_bridge_unavailable")?;
        let size = stream
            .read_u32()
            .await
            .map_err(|_| "library_bridge_unavailable")? as usize;
        if size > MAX_BRIDGE_RESPONSE {
            return Err("library_bridge_response_too_large");
        }
        let mut bytes = vec![0; size];
        stream
            .read_exact(&mut bytes)
            .await
            .map_err(|_| "library_bridge_unavailable")?;
        let response: BridgeResponse =
            serde_json::from_slice(&bytes).map_err(|_| "invalid_library_bridge_response")?;
        match (response.result, response.error) {
            (Some(value), None) => Ok(value),
            _ => Err("library_bridge_rejected"),
        }
    })
    .await
    .map_err(|_| "library_bridge_timeout")?
}
