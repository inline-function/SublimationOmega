//! JSON-RPC message framing and message shapes.
//!
//! The server speaks the `Content-Length` framing required by the Language
//! Server Protocol. Only stderr is ever used for logging; all protocol bytes
//! go through [`write_message`].

use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// JSON-RPC parse error.
pub const PARSE_ERROR: i64 = -32700;
/// JSON-RPC invalid request.
pub const INVALID_REQUEST: i64 = -32600;
/// JSON-RPC method not found.
pub const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC invalid params.
pub const INVALID_PARAMS: i64 = -32602;
/// JSON-RPC internal error.
pub const INTERNAL_ERROR: i64 = -32603;
/// LSP server not initialized.
pub const SERVER_NOT_INITIALIZED: i64 = -32002;
/// LSP request cancelled.
pub const REQUEST_CANCELLED: i64 = -32800;

/// Maximum accepted frame size (64 MiB).
const MAX_FRAME_SIZE: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        RpcError {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }
}

/// One JSON-RPC message.
///
/// Requests and notifications carry arbitrary `params`; handlers deserialize
/// them into the concrete `lsp-types` parameter type they expect.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Message {
    Request {
        jsonrpc: String,
        id: Value,
        method: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<Value>,
    },
    Notification {
        jsonrpc: String,
        method: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<Value>,
    },
    Response {
        jsonrpc: String,
        id: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<RpcError>,
    },
}

impl Message {
    pub fn request(id: Value, method: impl Into<String>, params: Option<Value>) -> Self {
        Message::Request {
            jsonrpc: "2.0".to_string(),
            id,
            method: method.into(),
            params,
        }
    }

    pub fn notification(method: impl Into<String>, params: Option<Value>) -> Self {
        Message::Notification {
            jsonrpc: "2.0".to_string(),
            method: method.into(),
            params,
        }
    }

    pub fn response_ok(id: Value, result: Value) -> Self {
        Message::Response {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn response_err(id: Value, error: RpcError) -> Self {
        Message::Response {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }

    pub fn method(&self) -> Option<&str> {
        match self {
            Message::Request { method, .. } | Message::Notification { method, .. } => Some(method),
            Message::Response { .. } => None,
        }
    }
}

/// A stable textual key for a request id, used by `$/cancelRequest`.
pub fn id_key(id: &Value) -> String {
    match id {
        Value::String(text) => format!("s:{text}"),
        other => format!("j:{other}"),
    }
}

/// Read one frame body. Returns `Ok(None)` on a clean end of stream.
pub fn read_frame<R: BufRead>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut line = String::new();
    let mut content_length: Option<usize> = None;
    let mut saw_header = false;

    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            if saw_header {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "EOF while reading message headers",
                ));
            }
            return Ok(None);
        }

        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if saw_header {
                break;
            }
            // Tolerate stray blank lines between frames.
            continue;
        }

        saw_header = true;
        let Some((name, value)) = trimmed.split_once(':') else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("malformed header line: {trimmed:?}"),
            ));
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            let value = value.trim();
            let length: usize = value.parse().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid Content-Length: {value:?}"),
                )
            })?;
            if length > MAX_FRAME_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("frame too large: {length} bytes"),
                ));
            }
            content_length = Some(length);
        }
    }

    let Some(length) = content_length else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing Content-Length header",
        ));
    };

    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    Ok(Some(body))
}

/// Write one framed JSON-RPC message.
pub fn write_message<W: Write>(writer: &mut W, message: &Message) -> io::Result<()> {
    let body = serde_json::to_vec(message).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to serialize message: {error}"),
        )
    })?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

/// Convenience constructor for a protocol error value.
pub fn error_value(code: i64, message: impl Into<String>) -> Value {
    serde_json::to_value(RpcError::new(code, message)).unwrap_or_else(|_| json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn roundtrips_a_request() {
        let message = Message::request(json!(1), "initialize", Some(json!({"x": 1})));
        let mut buffer = Vec::new();
        write_message(&mut buffer, &message).expect("write");

        let text = String::from_utf8(buffer.clone()).expect("utf8");
        assert!(text.starts_with("Content-Length: "));

        let mut cursor = Cursor::new(buffer);
        let body = read_frame(&mut cursor).expect("read").expect("frame");
        let decoded: Message = serde_json::from_slice(&body).expect("decode");
        match decoded {
            Message::Request { id, method, .. } => {
                assert_eq!(id, json!(1));
                assert_eq!(method, "initialize");
            }
            other => panic!("unexpected message: {other:?}"),
        }
        assert!(read_frame(&mut cursor).expect("eof").is_none());
    }

    #[test]
    fn accepts_lowercase_and_extra_headers() {
        let body = br#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
        let frame = format!(
            "content-length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n",
            body.len()
        );
        let mut input = Vec::new();
        input.extend_from_slice(frame.as_bytes());
        input.extend_from_slice(body);
        let mut cursor = Cursor::new(input);
        let body = read_frame(&mut cursor).expect("read").expect("frame");
        let decoded: Message = serde_json::from_slice(&body).expect("decode");
        assert_eq!(decoded.method(), Some("initialized"));
    }

    #[test]
    fn rejects_missing_content_length() {
        let input = b"Content-Type: application/json\r\n\r\n{}";
        let mut cursor = Cursor::new(&input[..]);
        let error = read_frame(&mut cursor).expect_err("must fail");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn reads_two_frames() {
        let one = Message::notification("a", None);
        let two = Message::notification("b", Some(json!({})));
        let mut buffer = Vec::new();
        write_message(&mut buffer, &one).expect("write one");
        write_message(&mut buffer, &two).expect("write two");

        let mut cursor = Cursor::new(buffer);
        let first: Message =
            serde_json::from_slice(&read_frame(&mut cursor).unwrap().unwrap()).expect("first");
        let second: Message =
            serde_json::from_slice(&read_frame(&mut cursor).unwrap().unwrap()).expect("second");
        assert_eq!(first.method(), Some("a"));
        assert_eq!(second.method(), Some("b"));
        assert!(read_frame(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn cancel_ids_are_distinct_for_strings_and_numbers() {
        assert_ne!(id_key(&json!(1)), id_key(&json!("1")));
        assert_eq!(id_key(&json!(1)), id_key(&json!(1)));
    }

    #[test]
    fn parse_error_value_has_code() {
        let value = error_value(PARSE_ERROR, "bad json");
        assert_eq!(value["code"], json!(PARSE_ERROR));
    }
}
