//! Local IPC wire protocol shared between `chromix-service` and `chromix`.
//!
//! Uses newline-delimited JSON over a local Windows Named Pipe
//! (`\\.\pipe\chromix-rgb-v1`) with a hard message-size cap so
//! untrusted/malformed lines can never exhaust memory.

use serde::{Deserialize, Serialize};

use crate::effect::EffectSpec;

/// Default local Windows Named Pipe path for the background lighting service.
pub const PIPE_NAME: &str = r"\\.\pipe\chromix-rgb-v1";

/// Hard upper bound for a single IPC JSON line (64 KiB).
pub const MAX_IPC_LINE_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    GetState,
    SetEffect { effect: EffectSpec },
    SetFps { fps: u32 },
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    Pong {
        version: String,
        fps: u32,
        device_count: usize,
    },
    State {
        effect: EffectSpec,
        fps: u32,
        device_count: usize,
    },
    Ok,
    Error {
        message: String,
    },
}

/// Parse one JSON IPC request line with size validation.
pub fn decode_request(line: &str) -> Result<IpcRequest, String> {
    if line.len() > MAX_IPC_LINE_BYTES {
        return Err(format!(
            "IPC message exceeds {} bytes",
            MAX_IPC_LINE_BYTES
        ));
    }
    serde_json::from_str(line.trim()).map_err(|err| err.to_string())
}

/// Encode an IPC response as a single newline-terminated JSON line.
pub fn encode_response(resp: &IpcResponse) -> Result<String, String> {
    let mut s = serde_json::to_string(resp).map_err(|err| err.to_string())?;
    s.push('\n');
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_request_and_response_round_trip() {
        let req = IpcRequest::SetEffect {
            effect: EffectSpec::default(),
        };
        let raw = serde_json::to_string(&req).expect("serialize");
        let parsed = decode_request(&raw).expect("decode");
        assert_eq!(parsed, req);

        let line = encode_response(&IpcResponse::Ok).expect("encode");
        assert!(line.ends_with('\n'));
    }

    #[test]
    fn rejects_oversized_ipc_payload() {
        let huge = "a".repeat(MAX_IPC_LINE_BYTES + 1);
        assert!(decode_request(&huge).is_err());
    }
}
