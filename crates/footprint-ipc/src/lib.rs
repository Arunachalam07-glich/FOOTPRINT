//! Local IPC between the FOOTPRINT Rust monitoring agent and native frontends.
//!
//! Transport: a local Windows named pipe (`\\.\pipe\footprint-agent-v1`) with an
//! ACL that grants full access only to the current user, Administrators and
//! LocalSystem. Remote clients are rejected by the pipe itself.
//!
//! Framing: newline-delimited UTF-8 JSON. Every request has a protocol version,
//! a request id and a command name. Responses echo the request id and either a
//! result or a structured error. Server-pushed events use `{"v":1,"event":..}`.
//! Message size is bounded in both directions.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL_VERSION: u32 = 1;
pub const PIPE_NAME: &str = "footprint-agent-v1";
/// Maximum accepted request line (bytes, including the trailing newline).
pub const MAX_REQUEST_BYTES: usize = 64 * 1024;
/// Maximum accepted event/response line (bytes). Guards the reader buffer.
pub const MAX_RESPONSE_BYTES: usize = 512 * 1024;
/// Commands accepted by the agent.
pub const COMMANDS: [&str; 6] = [
    "hello",
    "get_overview",
    "subscribe",
    "unsubscribe",
    "scan_now",
    "set_monitoring",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    pub id: u64,
    pub cmd: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

impl ErrorBody {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub v: u32,
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

impl Response {
    pub fn ok(id: u64, result: Value) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, error: ErrorBody) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            ok: false,
            result: None,
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub v: u32,
    pub event: String,
    pub data: Value,
}

impl Event {
    pub fn state(data: Value) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            event: "state".to_string(),
            data,
        }
    }
}

/// Validate protocol version and command name before dispatch.
pub fn validate_request(req: &Request) -> Result<(), ErrorBody> {
    if req.v != PROTOCOL_VERSION {
        return Err(ErrorBody::new(
            "unsupported_version",
            format!(
                "protocol version {} is not supported (expected {})",
                req.v, PROTOCOL_VERSION
            ),
        ));
    }
    if req.id == 0 {
        return Err(ErrorBody::new("invalid_request", "request id must be > 0"));
    }
    if !COMMANDS.contains(&req.cmd.as_str()) {
        return Err(ErrorBody::new(
            "unknown_command",
            format!("unknown command '{}'", req.cmd),
        ));
    }
    Ok(())
}

/// Serialize a value to one bounded JSON line.
pub fn encode_line<T: Serialize>(value: &T, max_bytes: usize) -> Result<Vec<u8>, ErrorBody> {
    let mut bytes = serde_json::to_vec(value)
        .map_err(|e| ErrorBody::new("internal", format!("serialization failed: {}", e)))?;
    bytes.push(b'\n');
    if bytes.len() > max_bytes {
        return Err(ErrorBody::new(
            "too_large",
            format!(
                "message of {} bytes exceeds the {} byte limit",
                bytes.len(),
                max_bytes
            ),
        ));
    }
    Ok(bytes)
}

/// Bounded line accumulator for newline-delimited JSON.
#[derive(Debug, Default)]
pub struct LineBuffer {
    buf: Vec<u8>,
}

impl LineBuffer {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    /// Append bytes read from the transport.
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// Pop the next complete line (without the newline).
    /// Returns `Err` if a single line exceeds `max_bytes`.
    pub fn next_line(&mut self, max_bytes: usize) -> Result<Option<Vec<u8>>, ErrorBody> {
        let Some(pos) = self.buf.iter().position(|b| *b == b'\n') else {
            if self.buf.len() > max_bytes {
                self.buf.clear();
                return Err(ErrorBody::new(
                    "too_large",
                    format!("message exceeds the {} byte limit", max_bytes),
                ));
            }
            return Ok(None);
        };
        if pos > max_bytes {
            self.buf.clear();
            return Err(ErrorBody::new(
                "too_large",
                format!("message exceeds the {} byte limit", max_bytes),
            ));
        }
        let line: Vec<u8> = self.buf.drain(..=pos).collect();
        Ok(Some(line[..pos].to_vec()))
    }
}

/// Parse one request line. Validation errors keep the request id when the JSON
/// could be parsed, so the client can match the error to its request.
pub fn parse_request_detailed(line: &[u8]) -> Result<Request, (u64, ErrorBody)> {
    let req: Request = serde_json::from_slice(line).map_err(|e| {
        (
            0,
            ErrorBody::new("invalid_request", format!("invalid JSON request: {}", e)),
        )
    })?;
    let id = req.id;
    validate_request(&req).map_err(|e| (id, e))?;
    Ok(req)
}

/// Parse one request line, dropping the request id on error.
pub fn parse_request(line: &[u8]) -> Result<Request, ErrorBody> {
    parse_request_detailed(line).map_err(|(_, e)| e)
}

/// Parse a boolean parameter from request params, if present.
pub fn param_bool(params: &Value, name: &str) -> Option<bool> {
    params.get(name).and_then(Value::as_bool)
}

pub mod transport;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_roundtrip() {
        let req = Request {
            v: 1,
            id: 7,
            cmd: "hello".into(),
            params: json!({}),
        };
        let line = encode_line(&req, MAX_REQUEST_BYTES).unwrap();
        assert_eq!(line.last(), Some(&b'\n'));
        let back = parse_request(&line[..line.len() - 1]).unwrap();
        assert_eq!(back.id, 7);
        assert_eq!(back.cmd, "hello");
    }

    #[test]
    fn rejects_bad_version_id_and_command() {
        let bad_version = Request {
            v: 2,
            id: 1,
            cmd: "hello".into(),
            params: Value::Null,
        };
        assert_eq!(
            validate_request(&bad_version).unwrap_err().code,
            "unsupported_version"
        );
        let bad_id = Request {
            v: 1,
            id: 0,
            cmd: "hello".into(),
            params: Value::Null,
        };
        assert_eq!(
            validate_request(&bad_id).unwrap_err().code,
            "invalid_request"
        );
        let bad_cmd = Request {
            v: 1,
            id: 1,
            cmd: "format_disk".into(),
            params: Value::Null,
        };
        assert_eq!(
            validate_request(&bad_cmd).unwrap_err().code,
            "unknown_command"
        );
        // Detailed parsing keeps the request id for structured errors.
        let line = br#"{"v":1,"id":42,"cmd":"format_disk"}"#;
        let (id, err) = parse_request_detailed(line).unwrap_err();
        assert_eq!(id, 42);
        assert_eq!(err.code, "unknown_command");
    }

    #[test]
    fn rejects_malformed_json() {
        let err = parse_request(b"{not json").unwrap_err();
        assert_eq!(err.code, "invalid_request");
    }

    #[test]
    fn line_buffer_splits_and_bounds() {
        let mut b = LineBuffer::new();
        b.push(b"{\"a\":1}\n{\"b\"");
        let first = b.next_line(64).unwrap().unwrap();
        assert_eq!(first, b"{\"a\":1}");
        assert!(b.next_line(64).unwrap().is_none());
        b.push(b":2}\n");
        assert_eq!(b.next_line(64).unwrap().unwrap(), b"{\"b\":2}");
        assert!(b.is_empty());

        let mut big = LineBuffer::new();
        big.push(&[b'x'; 100]);
        assert_eq!(big.next_line(64).unwrap_err().code, "too_large");
        assert!(big.is_empty());
    }

    #[test]
    fn encode_bounds_messages() {
        let value = json!({"data": "x".repeat(200)});
        assert_eq!(encode_line(&value, 64).unwrap_err().code, "too_large");
    }

    #[test]
    fn response_and_event_shapes() {
        let ok = Response::ok(3, json!({"a": 1}));
        let text = String::from_utf8(encode_line(&ok, 1024).unwrap()).unwrap();
        assert!(text.contains("\"ok\":true"));
        assert!(!text.contains("error"));
        let err = Response::err(4, ErrorBody::new("invalid_request", "bad"));
        let text = String::from_utf8(encode_line(&err, 1024).unwrap()).unwrap();
        assert!(text.contains("\"ok\":false"));
        assert!(text.contains("invalid_request"));
        let ev = Event::state(json!({"seq": 1}));
        let text = String::from_utf8(encode_line(&ev, 1024).unwrap()).unwrap();
        assert!(text.contains("\"event\":\"state\""));
    }
}
