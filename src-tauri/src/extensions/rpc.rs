//! JSON-RPC 2.0 framing: one JSON object per line.

use serde::Serialize;
use serde_json::{Value, json};

pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL: i64 = -32603;
    pub const CAPABILITY: i64 = -32000;
    pub const TIMEOUT: i64 = -32001;
    pub const CANCELLED: i64 = -32002;
    pub const NOT_AVAILABLE: i64 = -32003;
    pub const EXTENSION_ERROR: i64 = -32004;
}

#[derive(Debug, Clone, Serialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (code {})", self.message, self.code)
    }
}

#[derive(Debug)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Value,
        result: Result<Value, RpcError>,
    },
}

/// Parse one line. Envelope problems become `Err((id_if_known, error))`.
pub fn parse(line: &str) -> Result<Incoming, (Option<Value>, RpcError)> {
    let v: Value = serde_json::from_str(line).map_err(|e| {
        (
            None,
            RpcError::new(code::PARSE_ERROR, format!("invalid JSON: {e}")),
        )
    })?;
    let id = v.get("id").cloned();
    if let Err(errs) = super::schema::schema().validate("Message", &v) {
        return Err((
            id,
            RpcError::new(
                code::INVALID_REQUEST,
                format!("not a JSON-RPC 2.0 message: {}", errs.join("; ")),
            ),
        ));
    }
    let params = v.get("params").cloned().unwrap_or_else(|| json!({}));
    if let Some(method) = v.get("method").and_then(Value::as_str) {
        return Ok(match id {
            Some(id) => Incoming::Request {
                id,
                method: method.to_owned(),
                params,
            },
            None => Incoming::Notification {
                method: method.to_owned(),
                params,
            },
        });
    }
    let id = id.unwrap_or(Value::Null);
    if let Some(err) = v.get("error") {
        let e = RpcError {
            code: err["code"].as_i64().unwrap_or(code::INTERNAL),
            message: err["message"].as_str().unwrap_or("").to_owned(),
            data: err.get("data").cloned(),
        };
        return Ok(Incoming::Response { id, result: Err(e) });
    }
    Ok(Incoming::Response {
        id,
        result: Ok(v.get("result").cloned().unwrap_or(Value::Null)),
    })
}

pub fn request(id: u64, method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

pub fn notification(method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

pub fn response(id: &Value, result: &Result<Value, RpcError>) -> String {
    match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}).to_string(),
        Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}).to_string(),
    }
}
