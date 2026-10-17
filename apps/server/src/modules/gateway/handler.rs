//! The /mcp protocol handler: authentication, version negotiation, JSON-RPC
//! dispatch, tool aggregation + execution routing (SECURITY-SENSITIVE: every
//! request re-checks the bearer credential and session→user binding).

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use crate::app_state::AppState;
use crate::modules::gateway::jsonrpc::{IdValue, InboundMessage, OutboundResponse, RpcError};
use crate::platform::ApiError;
use crate::platform::metrics::ToolCallOutcome;

/// Protocol versions this gateway's downstream surface supports (ADR-0003).
const SUPPORTED_VERSIONS: [&str; 3] = ["2025-03-26", "2025-06-18", "2025-11-25"];

/// Responses listing supported protocol versions (spec server-validation rule).
fn mcp_supported_response() -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(serde_json::json!({
            "error": "unsupported_protocol_version",
            "supported": SUPPORTED_VERSIONS
        })),
    )
        .into_response()
}

fn rpc_response(response: OutboundResponse, session_header: Option<String>) -> Response {
    let mut response = (
        StatusCode::OK,
        axum::Json(serde_json::to_value(response).expect("serializable")),
    )
        .into_response();
    if let Some(session_id) = session_header {
        response.headers_mut().insert(
            "Mcp-Session-Id",
            header::HeaderValue::from_str(&session_id).expect("ascii"),
        );
    }
    response
}

/// POST /mcp — all JSON-RPC traffic.
pub async fn post_mcp(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    // ---- 1) Origin validation (DNS-rebinding mitigation; 403 per spec).
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if origin.is_some_and(|origin| !origin_allowed(&state, origin)) {
        return StatusCode::FORBIDDEN.into_response();
    }

    // ---- 2) Bearer authentication: SHA-256 verifier lookup, revocation checks.
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty());

    let verifier = match bearer {
        Some(token) => match state.gateway_credentials.verify(token).await {
            Ok(Some(credential)) => credential,
            Ok(None) => return unauthorized_response(),
            Err(e) => return ApiError::from(e).into_response(),
        },
        None => return unauthorized_response(),
    };

    // Record token use without blocking the protocol path.
    {
        let service = state.gateway_credentials.clone();
        let id = verifier.id;
        tokio::spawn(async move {
            service.record_use(id).await;
        });
    }

    // ---- 3) Per-credential rate limit.
    let rate_key = verifier.token_hash.clone();
    if !state.core.rate_limiter.check(&rate_key) {
        state.metrics.record_tool_call(ToolCallOutcome::Rejected);
        return (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({ "error": { "code": "rate_limited", "message": "too many requests" } })),
        )
            .into_response();
    }

    // ---- 4) Protocol-version header handling (missing header => 2025-03-26 default).
    let protocol_key = headers
        .get("MCP-Protocol-Version")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if let Some(version) = protocol_key {
        if !SUPPORTED_VERSIONS.contains(&version) {
            return mcp_supported_response();
        }
    } else {
        // missing => default era (per spec guidance)
    }

    // ---- 5) Body parse (single message only; batches rejected with 400).
    let message: InboundMessage = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(e) => {
            return bad_request(format!("malformed JSON-RPC message: {e}"));
        }
    };

    // ---- 6) Session validation: every non-initialize request requires a live
    // Mcp-Session-Id bound to the same owner as the bearer credential.
    if message.method != "initialize" {
        let valid = session_id_from(&headers)
            .and_then(|sid| state.core.sessions.get(&sid))
            .map(|session| session.owner_user_id == verifier.owner_user_id)
            .unwrap_or(false);
        if !valid {
            return bad_request("missing, expired, or unknown Mcp-Session-Id".into());
        }
    }

    // ---- 7) Dispatch.
    match handle_message(state, &message, &verifier, protocol_key).await {
        DispatchResult::Response(response) => response,
        DispatchResult::Accepted => (StatusCode::ACCEPTED, ()).into_response(),
        DispatchResult::Error(err) => {
            let id = message.id.clone();
            rpc_response(OutboundResponse::failure(id, err), None)
        }
    }
}

pub async fn get_mcp() -> Response {
    // We offer no standalone SSE stream (no server-initiated messages); the
    // spec allows 405 for servers that do not provide it.
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

/// DELETE /mcp — terminate the protocol session.
pub async fn delete_mcp(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let session_id = session_id_from(&headers);
    match session_id.map(|id| (id.clone(), state.core.sessions.remove(&id))) {
        Some((_, true)) => StatusCode::NO_CONTENT.into_response(),
        Some((_, false)) | None => bad_request("missing or unknown Mcp-Session-Id header".into()),
    }
}

pub fn method_405() -> Response {
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

fn session_id_from(headers: &HeaderMap) -> Option<String> {
    headers
        .get("Mcp-Session-Id")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string)
}

fn origin_allowed(state: &AppState, origin: &str) -> bool {
    let allowed = &state.config.allowed_origins;
    if allowed.is_empty() {
        return true; // no restriction configured (dev default includes localhost)
    }
    allowed
        .iter()
        .any(|allowed_origin| match allowed_origin.ends_with('*') {
            true => origin.starts_with(allowed_origin.trim_end_matches('*')),
            false => origin == allowed_origin.as_str(),
        })
}

fn unauthorized_response() -> Response {
    let mut response = (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({
            "error": { "code": "unauthorized", "message": "invalid or revoked gateway credential" }
        })),
    )
        .into_response();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_static("Bearer"),
    );
    response
}

fn bad_request(message: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(serde_json::json!({ "error": message })),
    )
        .into_response()
}

enum DispatchResult {
    Response(Response),
    Accepted,
    Error(RpcError),
}

async fn handle_message(
    state: AppState,
    message: &InboundMessage,
    verifier: &crate::modules::credentials::GatewayCredentialVerifier,
    protocol_header: Option<&str>,
) -> DispatchResult {
    let is_request = message.is_request();
    let id = message.id.clone();

    match message.method.as_str() {
        "initialize" => {
            handle_initialize(&state, verifier, is_request, id, message.params.clone()).await
        }
        "notifications/initialized"
        | "notifications/cancelled"
        | "notifications/progress"
        | "notifications/roots/list_changed" => {
            if is_request {
                DispatchResult::Error(RpcError::invalid_params())
            } else {
                DispatchResult::Accepted
            }
        }
        "ping" => {
            if is_request {
                DispatchResult::Response(rpc_response(
                    OutboundResponse::success(id, serde_json::json!({})),
                    None,
                ))
            } else {
                DispatchResult::Accepted
            }
        }
        "tools/list" => {
            if !is_request {
                return DispatchResult::Accepted;
            }
            handle_tools_list(&state, verifier, id).await
        }
        "tools/call" => {
            if !is_request {
                return DispatchResult::Accepted;
            }
            handle_tools_call(
                &state,
                verifier,
                id,
                message.params.clone(),
                protocol_header,
            )
            .await
        }
        "resources/list" | "prompts/list" | "resources/read" | "prompts/get" => {
            // Resource/prompt proxying is out of the MVP surface (ADR-0005):
            // clients see tools only.
            if is_request {
                DispatchResult::Error(RpcError::method_not_found())
            } else {
                DispatchResult::Accepted
            }
        }
        other => {
            let _ = other;
            if is_request {
                DispatchResult::Error(RpcError::method_not_found())
            } else {
                DispatchResult::Accepted
            }
        }
    }
}

async fn handle_initialize(
    state: &AppState,
    verifier: &crate::modules::credentials::GatewayCredentialVerifier,
    is_request: bool,
    id: Option<IdValue>,
    params: Option<Value>,
) -> DispatchResult {
    if !is_request {
        return DispatchResult::Accepted;
    }

    // Negotiate: echo the requested version when we support it; otherwise
    // respond with our newest supported version (2025-11-25).
    let requested = params
        .as_ref()
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str);
    let chosen = match requested {
        Some(v) if SUPPORTED_VERSIONS.contains(&v) => v,
        Some(unsupported) => {
            tracing::info!(version = %unsupported, "client requested unsupported protocol version; negotiating down");
            "2025-11-25"
        }
        None => "2025-11-25",
    };

    let session_id = state
        .core
        .sessions
        .create(verifier.owner_user_id, chosen.to_string());

    let result = serde_json::json!({
        "protocolVersion": chosen,
        "capabilities": {
            "tools": { "listChanged": false }
        },
        "serverInfo": {
            "name": "stein-gate",
            "version": env!("CARGO_PKG_VERSION")
        }
    });
    DispatchResult::Response(rpc_response(
        OutboundResponse::success(id, result),
        Some(session_id),
    ))
}

async fn handle_tools_list(
    state: &AppState,
    verifier: &crate::modules::credentials::GatewayCredentialVerifier,
    id: Option<IdValue>,
) -> DispatchResult {
    // Live-first aggregation with snapshot fallback per connection.
    match state
        .connections
        .gateway_visible_tools(verifier.owner_user_id)
        .await
    {
        Ok(tools) => {
            let tool_entries: Vec<Value> = tools
                .iter()
                .map(|tool| {
                    serde_json::json!({
                        "name": tool.gateway_tool_name,
                        "title": tool.title,
                        "description": tool.description,
                        "inputSchema": tool.input_schema,
                    })
                })
                .collect();
            DispatchResult::Response(rpc_response(
                OutboundResponse::success(id, serde_json::json!({ "tools": tool_entries })),
                None,
            ))
        }
        Err(e) => {
            state.metrics.record_tool_call(ToolCallOutcome::Error);
            DispatchResult::Error(RpcError::internal_data(format!(
                "failed to aggregate tools: {e}"
            )))
        }
    }
}

async fn handle_tools_call(
    state: &AppState,
    verifier: &crate::modules::credentials::GatewayCredentialVerifier,
    id: Option<IdValue>,
    params: Option<Value>,
    protocol_header: Option<&str>,
) -> DispatchResult {
    let _ = protocol_header;

    let requested_name = params
        .as_ref()
        .and_then(|params| params.get("name"))
        .and_then(Value::as_str);
    let arguments = params
        .as_ref()
        .and_then(|params| params.get("arguments"))
        .and_then(Value::as_object)
        .cloned();

    let requested_name = match requested_name {
        Some(name) => name,
        None => return DispatchResult::Error(RpcError::invalid_params()),
    };

    // Resolve the namespaced tool strictly within the caller's own connections.
    let (connection, upstream_tool) = match state
        .connections
        .resolve_gateway_tool(verifier.owner_user_id, requested_name)
        .await
    {
        Ok(Some(pair)) => pair,
        Ok(None) => {
            state.metrics.record_tool_call(ToolCallOutcome::Rejected);
            return DispatchResult::Error(RpcError::tool_execution(format!(
                "unknown tool: {requested_name}"
            )));
        }
        Err(e) => {
            state.metrics.record_tool_call(ToolCallOutcome::Rejected);
            return DispatchResult::Error(RpcError::internal_data(format!(
                "tool resolution failed: {e}"
            )));
        }
    };

    let bearer = match state.connections.upstream_bearer(&connection).await {
        Ok(bearer) => bearer,
        Err(e) => {
            state.metrics.record_tool_call(ToolCallOutcome::Error);
            return DispatchResult::Error(RpcError::tool_execution(e.to_string()));
        }
    };

    // Upstream acquisition is identity-bound to this gateway's connection id;
    // clients cannot steer requests to arbitrary upstreams (PLAN §5.4).
    let service = match state
        .connections
        .upstream()
        .acquire(connection.id, &connection.server_url, bearer)
        .await
    {
        Ok(service) => service,
        Err(e) => {
            state.metrics.record_tool_call(ToolCallOutcome::Error);
            return DispatchResult::Error(RpcError::tool_execution(format!(
                "upstream connection failed: {}",
                e.as_message()
            )));
        }
    };

    let call_result = state
        .connections
        .upstream()
        .call_tool(&service, &upstream_tool, arguments)
        .await;

    match call_result {
        Ok(result) => {
            state.metrics.record_tool_call(ToolCallOutcome::Success);
            crate::modules::audit::record(
                &state.pool,
                Some(verifier.owner_user_id),
                "gateway.tool_executed",
                Some("connection"),
                Some(connection.id),
                serde_json::json!({ "tool": upstream_tool, "ok": true }),
            )
            .await;
            let result_json =
                serde_json::to_value(&result).unwrap_or_else(|_| serde_json::json!({}));
            DispatchResult::Response(rpc_response(
                OutboundResponse::success(id, result_json),
                None,
            ))
        }
        Err(e) => {
            state.metrics.record_tool_call(ToolCallOutcome::Error);
            crate::modules::audit::record(
                &state.pool,
                Some(verifier.owner_user_id),
                "gateway.tool_executed",
                Some("connection"),
                Some(connection.id),
                serde_json::json!({ "tool": upstream_tool, "ok": false }),
            )
            .await;
            DispatchResult::Error(RpcError::tool_execution(e.as_message()))
        }
    }
}

impl RpcError {
    pub fn internal_data(data: String) -> Self {
        Self {
            code: -32603,
            message: "Internal error".into(),
            data: Some(serde_json::json!(data)),
        }
    }
}
