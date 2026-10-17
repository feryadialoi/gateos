//! JSON-RPC 2.0 message types (the subset MCP uses over Streamable HTTP).

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum IdValue {
    Number(i64),
    String(String),
}

impl IdValue {
    pub fn into_value(self) -> Value {
        match self {
            Self::Number(n) => Value::from(n),
            Self::String(s) => Value::from(s),
        }
    }

    pub fn as_value(&self) -> Value {
        self.clone().into_value()
    }
}

/// A JSON-RPC message as sent by MCP clients over HTTP POST:
/// a request (has `id`), or a notification (no `id`).
#[derive(Debug, Deserialize)]
pub struct InboundMessage {
    pub jsonrpc: Option<String>,
    #[serde(default)]
    pub id: Option<IdValue>,
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

impl InboundMessage {
    pub fn is_request(&self) -> bool {
        self.id.is_some()
    }
}

#[derive(Debug, Serialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn method_not_found() -> Self {
        Self {
            code: -32601,
            message: "Method not found".into(),
            data: None,
        }
    }

    pub fn invalid_params() -> Self {
        Self {
            code: -32602,
            message: "Invalid params".into(),
            data: None,
        }
    }

    pub fn internal() -> Self {
        Self {
            code: -32603,
            message: "Internal error".into(),
            data: None,
        }
    }

    pub fn tool_execution(message: String) -> Self {
        Self {
            code: -32000,
            message,
            data: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct OutboundResponse {
    pub jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<IdValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl OutboundResponse {
    pub fn success(id: Option<IdValue>, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn failure(id: Option<IdValue>, error: RpcError) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_requests_and_notifications() {
        let req: InboundMessage =
            serde_json::from_str(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#)
                .unwrap();
        assert!(req.is_request());
        assert_eq!(req.id, Some(IdValue::Number(1)));

        let notif: InboundMessage =
            serde_json::from_str(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .unwrap();
        assert!(!notif.is_request());
        assert_eq!(notif.method, "notifications/initialized");
    }

    #[test]
    fn numeric_and_string_ids() {
        let s: InboundMessage =
            serde_json::from_str(r#"{"jsonrpc":"2.0","id":"abc-1","method":"ping"}"#).unwrap();
        assert_eq!(s.id, Some(IdValue::String("abc-1".into())));
    }

    #[test]
    fn success_response_shape() {
        let response =
            OutboundResponse::success(Some(IdValue::Number(3)), serde_json::json!({ "tools": [] }));
        let json = serde_json::to_value(&response).unwrap();
        assert_eq!(json["jsonrpc"], "2.0");
        assert_eq!(json["id"], 3);
        assert_eq!(json["result"]["tools"], serde_json::Value::Array(vec![]));
        assert!(json.get("error").is_none());
    }

    #[test]
    fn error_response_shape() {
        let response =
            OutboundResponse::failure(Some(IdValue::Number(1)), RpcError::method_not_found());
        let json = serde_json::to_value(&response).unwrap();
        assert_eq!(json["error"]["code"], -32601);
        assert!(json.get("result").is_none());
    }
}
