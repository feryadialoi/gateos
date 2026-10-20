//! The /mcp protocol handler: authentication, version negotiation, JSON-RPC
//! dispatch, tool aggregation + execution routing (SECURITY-SENSITIVE: every
//! request re-checks the caller's credential or OAuth grant and the
//! session→user binding).

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use crate::app_state::AppState;
use crate::modules::gateway::jsonrpc::{IdValue, InboundMessage, OutboundResponse, RpcError};
use crate::platform::ApiError;
use crate::platform::metrics::ToolCallOutcome;
use tracing::Instrument as _;

/// Upstream failure → bounded `error_kind` label (PLAN §7: never raw
/// error strings or arguments as labels/attributes).
fn upstream_error_kind(
    e: &crate::modules::connections::infrastructure::mcp_client::UpstreamError,
) -> &'static str {
    use crate::modules::connections::infrastructure::mcp_client::UpstreamError;
    match e {
        UpstreamError::Ssrf(_) => "ssrf",
        UpstreamError::Timeout => "upstream_timeout",
        UpstreamError::Other(_) => "upstream_call",
    }
}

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

fn metadata_url_for(state: &AppState, endpoint: Option<&String>) -> String {
    let base = state.config.public_mcp_base_url.trim_end_matches('/');
    match endpoint {
        Some(endpoint) => {
            format!("{base}/.well-known/oauth-protected-resource/mcp/v/{endpoint}")
        }
        None => format!("{base}/.well-known/oauth-protected-resource/mcp"),
    }
}

/// 401 with the RFC 6750 + MCP auth-framework challenge: agents discover the
/// protected-resource metadata here and complete the browser-consented OAuth
/// flow instead of pasting static tokens.
fn unauthorized_response(state: &AppState, endpoint: Option<&String>) -> Response {
    let mut response = (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({
            "error": { "code": "unauthorized", "message": "invalid or expired credential" }
        })),
    )
        .into_response();
    let prm = metadata_url_for(state, endpoint);
    let challenge = format!("Bearer resource_metadata=\"{prm}\", scope=\"mcp\"");
    if let Ok(value) = header::HeaderValue::from_str(&challenge) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

fn bad_request(message: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(serde_json::json!({ "error": message })),
    )
        .into_response()
}

/// POST /mcp — all JSON-RPC traffic (global endpoint).
pub async fn post_mcp(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    post_mcp_for(state, headers, body, None).await
}

/// POST /mcp/v/{endpoint} — per-virtual-server endpoint. The path segment is
/// only a stable lookup key: it must match the caller's stored credential
/// scope, otherwise the request is rejected with the same non-enumerating 401
/// as an unknown credential (ADR-0007).
pub async fn post_mcp_endpoint(
    State(state): State<AppState>,
    axum::extract::Path(endpoint): axum::extract::Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    post_mcp_for(state, headers, body, Some(endpoint)).await
}

async fn post_mcp_for(
    state: AppState,
    headers: HeaderMap,
    body: Bytes,
    endpoint: Option<String>,
) -> Response {
    // ---- 1) Origin validation (DNS-rebinding mitigation; 403 per spec).
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if origin.is_some_and(|origin| !origin_allowed(&state, origin)) {
        return StatusCode::FORBIDDEN.into_response();
    }

    // ---- 2) Bearer authentication: static gateway credentials OR client-app
    // OAuth grants (SSO-consented), resolved by prefix then hash lookup.
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty());

    let caller = match bearer {
        Some(token) => match resolve_caller(&state, token).await {
            Ok(Some(caller)) => caller,
            Ok(None) => return unauthorized_response(&state, endpoint.as_ref()),
            Err(e) => return e.into_response(),
        },
        None => return unauthorized_response(&state, endpoint.as_ref()),
    };

    // ---- 2b) Endpoint/scope binding: a path identifier must match the
    // caller's credential scope; a scoped credential may not hop servers and
    // an unscoped credential may not use virtual-server paths at all.
    if let Some(endpoint) = &endpoint {
        let match_ = match caller.virtual_server {
            Some(scope) => state
                .servers
                .endpoint_matches(caller.user_id, scope, endpoint)
                .await
                .unwrap_or(false),
            None => false,
        };
        if !match_ {
            return unauthorized_response(&state, Some(endpoint));
        }
    }

    // ---- 3) Per-credential rate limit (keyed by the presented secret's hash).
    let rate_key = crate::platform::crypto::hash_token(bearer.expect("checked above"));
    if !state.core.rate_limiter.check(&rate_key) {
        state.metrics.record_tool_call(ToolCallOutcome::Rejected);
        return (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({
                "error": { "code": "rate_limited", "message": "too many requests" }
            })),
        )
            .into_response();
    }

    // ---- 4) Protocol-version header: missing => 2025-03-26 default (spec).
    let protocol_key = headers
        .get("MCP-Protocol-Version")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if let Some(version) = protocol_key
        && !SUPPORTED_VERSIONS.contains(&version)
    {
        return mcp_supported_response();
    }

    // ---- 5) Body parse (single message only; batches rejected with 400).
    let message: InboundMessage = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(e) => return bad_request(format!("malformed JSON-RPC message: {e}")),
    };

    // ---- 6) Session validation: every non-initialize request requires a
    // live Mcp-Session-Id bound to the same owner *and the same virtual-server
    // scope* as the presented credential (a scoped session cannot be
    // continued by an unscoped or differently-scoped credential of the same
    // user, and vice versa).
    if message.method != "initialize" {
        let valid = session_id_from(&headers)
            .and_then(|sid| state.core.sessions.get(&sid))
            .map(|session| {
                session.owner_user_id == caller.user_id
                    && session.virtual_server == caller.virtual_server
            })
            .unwrap_or(false);
        if !valid {
            return bad_request("missing, expired, or unknown Mcp-Session-Id".into());
        }
    }

    // ---- 7) Dispatch. The dispatch span nests under the per-request
    // `http.request` span, so an OTLP collector sees the full request chain.
    let method_name = message.method.clone();
    let dispatch_span = tracing::info_span!("mcp.dispatch", method = %method_name);
    match handle_message(state, &message, &caller, protocol_key)
        .instrument(dispatch_span)
        .await
    {
        DispatchResult::Response(response) => response,
        DispatchResult::Accepted => (StatusCode::ACCEPTED, ()).into_response(),
        DispatchResult::Error(err) => {
            let id = message.id.clone();
            rpc_response(OutboundResponse::failure(id, err), None)
        }
    }
}

/// GET /mcp and /mcp/v/{endpoint} (streamable HTTP SSE stream) — we send no
/// server-initiated protocol messages, but the stream itself must exist:
/// agents like opencode open it after the token exchange and treat a 405 -
/// 200 keepalive stream - as fatal. Unauthenticated callers get the 401
/// OAuth challenge (agents start the flow from it).
pub async fn get_mcp(State(state): State<AppState>, headers: HeaderMap) -> Response {
    sse_stream_response(&state, &headers, None).await
}

pub async fn get_mcp_endpoint(
    State(state): State<AppState>,
    axum::extract::Path(endpoint): axum::extract::Path<String>,
    headers: HeaderMap,
) -> Response {
    sse_stream_response(&state, &headers, Some(&endpoint)).await
}

async fn sse_stream_response(
    state: &AppState,
    headers: &HeaderMap,
    endpoint: Option<&String>,
) -> Response {
    // 1) Bearer authentication (oauth challenge on failure).
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let caller = match bearer {
        Some(token) => match resolve_caller(state, token).await {
            Ok(Some(caller)) => caller,
            Ok(None) => return unauthorized_response(state, endpoint),
            Err(e) => return e.into_response(),
        },
        None => return unauthorized_response(state, endpoint),
    };

    // 2) Endpoint/scope binding, same as POST: a scoped credential may not
    //    hop servers; an unscoped credential may not use virtual paths.
    if let Some(endpoint) = endpoint {
        let match_ = match caller.virtual_server {
            Some(scope) => state
                .servers
                .endpoint_matches(caller.user_id, scope, endpoint)
                .await
                .unwrap_or(false),
            None => false,
        };
        if !match_ {
            return unauthorized_response(state, Some(endpoint));
        }
    }

    // 3) The stream continues an established session (owner + scope bound);
    //    without one, GET has no protocol meaning.
    let session_ok = session_id_from(headers)
        .and_then(|sid| state.core.sessions.get(&sid))
        .map(|session| {
            session.owner_user_id == caller.user_id
                && session.virtual_server == caller.virtual_server
        })
        .unwrap_or(false);
    if !session_ok {
        return bad_request("missing, expired, or unknown Mcp-Session-Id".into());
    }

    // 4) Keepalive-only SSE stream until the client disconnects.
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::convert::Infallible>>(8);
    tokio::spawn(async move {
        let mut keepalive = tokio::time::interval(std::time::Duration::from_secs(15));
        keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            keepalive.tick().await;
            if tx
                .send(Ok(Bytes::from_static(b": keepalive\n\n")))
                .await
                .is_err()
            {
                break; // client disconnected
            }
        }
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(axum::body::Body::from_stream(
            tokio_stream::wrappers::ReceiverStream::new(rx),
        ))
        .expect("static SSE response shape")
}

/// DELETE /mcp — terminate the protocol session.
/// DELETE /mcp/v/{endpoint} — same; the Mcp-Session-Id is a random secret
/// bound to one owner AND one virtual-server scope, so it is itself the
/// capability, and the path adds nothing to validate.
pub async fn delete_mcp(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let removed = session_id_from(&headers)
        .map(|id| state.core.sessions.remove(&id))
        .unwrap_or(false);
    if removed {
        StatusCode::NO_CONTENT.into_response()
    } else {
        bad_request("missing or unknown Mcp-Session-Id header".into())
    }
}

pub async fn delete_mcp_endpoint(state: State<AppState>, headers: HeaderMap) -> Response {
    delete_mcp(state, headers).await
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

/// Authenticated /mcp caller: a static gateway credential (`api-key`) or a
/// client-app OAuth grant (SSO-consented coding agent, keyed by client name).
/// `virtual_server` is the credential's stored scope (ADR-0007): `None` keeps
/// the legacy global view; `Some` pins every lookup to that one server. The
/// scope is authoritative; paths and request bodies can only narrow checks,
/// never widen it.
#[derive(Debug, Clone)]
pub struct AuthedCaller {
    pub user_id: uuid::Uuid,
    pub via: String,
    pub virtual_server: Option<uuid::Uuid>,
}

async fn resolve_caller(state: &AppState, token: &str) -> Result<Option<AuthedCaller>, ApiError> {
    match state.gateway_credentials.verify(token).await {
        Ok(Some(credential)) => {
            let service = state.gateway_credentials.clone();
            let id = credential.id;
            tokio::spawn(async move {
                service.record_use(id).await;
            });
            return Ok(Some(AuthedCaller {
                user_id: credential.owner_user_id,
                via: "api-key".to_string(),
                virtual_server: credential.virtual_server_id,
            }));
        }
        Ok(None) => {}
        Err(e) => return Err(e.into()),
    }

    match super::clientauth::verify_grant(&state.pool, token).await {
        Ok(Some(grant)) => {
            let pool = state.pool.clone();
            let grant_id = grant.id;
            tokio::spawn(async move {
                super::clientauth::record_grant_use(&pool, grant_id).await;
            });
            Ok(Some(AuthedCaller {
                user_id: grant.user_id,
                via: grant.client_name,
                virtual_server: grant.virtual_server_id,
            }))
        }
        Ok(None) => Ok(None),
        Err(e) => Err(ApiError::from(e)),
    }
}

enum DispatchResult {
    Response(Response),
    Accepted,
    Error(RpcError),
}

async fn handle_message(
    state: AppState,
    message: &InboundMessage,
    caller: &AuthedCaller,
    protocol_header: Option<&str>,
) -> DispatchResult {
    let is_request = message.is_request();
    let id = message.id.clone();

    match message.method.as_str() {
        "initialize" => {
            handle_initialize(&state, caller, is_request, id, message.params.clone()).await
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
            handle_tools_list(&state, caller, id).await
        }
        "tools/call" => {
            if !is_request {
                return DispatchResult::Accepted;
            }
            handle_tools_call(&state, caller, id, message.params.clone(), protocol_header).await
        }
        "resources/list" | "prompts/list" | "resources/read" | "prompts/get" => {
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
    caller: &AuthedCaller,
    is_request: bool,
    id: Option<IdValue>,
    params: Option<Value>,
) -> DispatchResult {
    if !is_request {
        return DispatchResult::Accepted;
    }

    // Negotiate: echo the requested version when supported; otherwise respond
    // with our newest supported version.
    let requested = params
        .as_ref()
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str);
    let chosen = match requested {
        Some(v) if SUPPORTED_VERSIONS.contains(&v) => v,
        Some(unsupported) => {
            tracing::info!(version = %unsupported, via = %caller.via, "client requested unsupported protocol version; negotiating down");
            "2025-11-25"
        }
        None => "2025-11-25",
    };

    let session_id =
        state
            .core
            .sessions
            .create(caller.user_id, caller.virtual_server, chosen.to_string());

    let result = serde_json::json!({
        "protocolVersion": chosen,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "gateos", "version": env!("CARGO_PKG_VERSION") }
    });
    DispatchResult::Response(rpc_response(
        OutboundResponse::success(id, result),
        Some(session_id),
    ))
}

async fn handle_tools_list(
    state: &AppState,
    caller: &AuthedCaller,
    id: Option<IdValue>,
) -> DispatchResult {
    // Scoped callers see exactly their virtual server's enabled mappings;
    // unscoped callers get the legacy all-connections view.
    let entries: Vec<Value> = match caller.virtual_server {
        Some(scope) => match state.servers.visible_tools(caller.user_id, scope).await {
            Ok(tools) => {
                state.metrics.record_virtual_discovery("allowed");
                crate::modules::audit::record(
                    &state.pool,
                    Some(caller.user_id),
                    "gateway.vs_discovered",
                    Some("virtual_server"),
                    Some(scope),
                    serde_json::json!({ "tools": tools.len(), "via": caller.via }),
                )
                .await;
                tools
                    .iter()
                    .map(|tool| {
                        serde_json::json!({
                            "name": tool.public_name,
                            "title": tool.title,
                            "description": tool.description,
                            "inputSchema": tool.input_schema,
                            // GateOS extension: surfaced so clients can ask the
                            // human before calling; enforcement stays server-side
                            // either way (ADR-0007).
                            "requireConfirmation": tool.requires_confirmation,
                        })
                    })
                    .collect()
            }
            Err(e) => {
                state.metrics.record_virtual_discovery("error");
                state.metrics.record_tool_call(ToolCallOutcome::Error);
                return DispatchResult::Error(RpcError::internal_data(format!(
                    "virtual tool discovery failed: {e}"
                )));
            }
        },
        None => match state
            .connections
            .gateway_visible_tools(caller.user_id)
            .await
        {
            Ok(tools) => tools
                .iter()
                .map(|tool| {
                    serde_json::json!({
                        "name": tool.gateway_tool_name,
                        "title": tool.title,
                        "description": tool.description,
                        "inputSchema": tool.input_schema,
                    })
                })
                .collect(),
            Err(e) => {
                state.metrics.record_tool_call(ToolCallOutcome::Error);
                return DispatchResult::Error(RpcError::internal_data(format!(
                    "failed to aggregate tools: {e}"
                )));
            }
        },
    };
    DispatchResult::Response(rpc_response(
        OutboundResponse::success(id, serde_json::json!({ "tools": entries })),
        None,
    ))
}

async fn handle_tools_call(
    state: &AppState,
    caller: &AuthedCaller,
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

    // Resolve the entered public name through the caller's authorization
    // scope. Scoped callers route only through stored virtual-server mappings
    // (never via namespace parsing); unscoped callers keep the legacy
    // `{connection-slug}__{tool}` resolution over their own connections.
    let (connection, upstream_tool, mapping) = match caller.virtual_server {
        Some(scope) => {
            match state
                .servers
                .resolve_for_call(caller.user_id, scope, requested_name)
                .await
            {
                Ok(crate::modules::servers::application::VirtualResolution::Ready(call)) => {
                    let mapping = call.mapping;
                    let connection = call.connection;
                    (connection, mapping.upstream_name.clone(), Some(mapping))
                }
                Ok(denied) => {
                    let reason = match denied {
                        crate::modules::servers::application::VirtualResolution::NotFound => {
                            "unknown_tool"
                        }
                        crate::modules::servers::application::VirtualResolution::ServerDisabled => {
                            "virtual_server_disabled"
                        }
                        crate::modules::servers::application::VirtualResolution::MappingDisabled => {
                            "mapping_disabled"
                        }
                        crate::modules::servers::application::VirtualResolution::MappingStale => {
                            "mapping_stale"
                        }
                        crate::modules::servers::application::VirtualResolution::ConnectionDisabled => {
                            "upstream_connection_disabled"
                        }
                        crate::modules::servers::application::VirtualResolution::ConnectionUnavailable => {
                            "upstream_connection_unavailable"
                        }
                        crate::modules::servers::application::VirtualResolution::RequiresConfirmation => {
                            "requires_confirmation"
                        }
                        crate::modules::servers::application::VirtualResolution::Ready { .. } => {
                            "unknown_tool" // unreachable
                        }
                    };
                    state.metrics.record_tool_call(ToolCallOutcome::Rejected);
                    state.metrics.record_tool_error(
                        crate::platform::metrics::VIRTUAL_NAMESPACE,
                        "policy_denied",
                    );
                    crate::modules::audit::record(
                        &state.pool,
                        Some(caller.user_id),
                        "gateway.vs_denied",
                        Some("virtual_server"),
                        Some(scope),
                        serde_json::json!({ "tool": requested_name, "reason": reason, "via": caller.via }),
                    )
                    .await;
                    return DispatchResult::Error(RpcError::tool_execution(format!(
                        "tool unavailable: {requested_name}"
                    )));
                }
                Err(_) => {
                    state.metrics.record_tool_call(ToolCallOutcome::Rejected);
                    state.metrics.record_tool_error(
                        crate::platform::metrics::VIRTUAL_NAMESPACE,
                        "resolution_failed",
                    );
                    return DispatchResult::Error(RpcError::internal_data(format!(
                        "tool resolution failed: {requested_name}"
                    )));
                }
            }
        }
        None => {
            // Resolve the namespaced tool strictly within the caller's own connections.
            match state
                .connections
                .resolve_gateway_tool(caller.user_id, requested_name)
                .await
            {
                Ok(Some(pair)) => (pair.0, pair.1, None),
                Ok(None) => {
                    state.metrics.record_tool_call(ToolCallOutcome::Rejected);
                    state.metrics.record_tool_error(
                        crate::platform::metrics::UNRESOLVED_NAMESPACE,
                        "unknown_tool",
                    );
                    return DispatchResult::Error(RpcError::tool_execution(format!(
                        "unknown tool: {requested_name}"
                    )));
                }
                Err(_) => {
                    state.metrics.record_tool_call(ToolCallOutcome::Rejected);
                    state.metrics.record_tool_error(
                        crate::platform::metrics::UNRESOLVED_NAMESPACE,
                        "resolution_failed",
                    );
                    return DispatchResult::Error(RpcError::internal_data(format!(
                        "tool resolution failed: {requested_name}"
                    )));
                }
            }
        }
    };

    // Bounded telemetry namespace: the connection slug (legacy) or the
    // constant virtual label — never the raw tool name, ids, or call
    // arguments (PLAN §7/§15). Unbounded keys do not exist.
    let tool_namespace = match &mapping {
        Some(_) => crate::platform::metrics::VIRTUAL_NAMESPACE.to_string(),
        None => crate::modules::connections::domain::sanitize_tool_part(&connection.slug),
    };
    let span = crate::platform::telemetry::tool_execution_span(&tool_namespace, &upstream_tool);

    // Per-mapping request ceiling (virtual path only; ADR-0007 policies).
    if let Some(mapping) = &mapping
        && let Some(max_request) = mapping.maximum_request_bytes
    {
        // The arguments serialize size is the request we are about to send.
        let arguments_size = arguments
            .as_ref()
            .map(serde_json::to_vec)
            .transpose()
            .map(|size| size.unwrap_or_default().len())
            .unwrap_or(0);
        if arguments_size > usize::try_from(max_request).unwrap_or(usize::MAX) {
            state.metrics.record_tool_call(ToolCallOutcome::Rejected);
            state
                .metrics
                .record_tool_error(&tool_namespace, "policy_denied");
            return DispatchResult::Error(RpcError::tool_execution(
                "request exceeds the configured size limit for this capability".to_string(),
            ));
        }
    }

    let bearer = match state.connections.upstream_bearer(&connection).await {
        Ok(bearer) => bearer,
        Err(_) => {
            state
                .metrics
                .record_tool_call_in(&tool_namespace, ToolCallOutcome::Error);
            state
                .metrics
                .record_tool_error(&tool_namespace, "credentials_unavailable");
            return DispatchResult::Error(RpcError::tool_execution(
                "failed to resolve upstream credential".to_string(),
            ));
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
            state
                .metrics
                .record_tool_call_in(&tool_namespace, ToolCallOutcome::Error);
            state
                .metrics
                .record_tool_error(&tool_namespace, upstream_error_kind(&e));
            return DispatchResult::Error(RpcError::tool_execution(format!(
                "upstream connection failed: {}",
                e.as_message()
            )));
        }
    };

    let started = std::time::Instant::now();
    let call_future = state
        .connections
        .upstream()
        .call_tool(&service, &upstream_tool, arguments)
        .instrument(span.clone());
    // Additional per-mapping deadline on top of the global CALL_TIMEOUT.
    let call_result = match mapping
        .as_ref()
        .and_then(|m| m.timeout_ms)
        .filter(|t| *t > 0)
    {
        Some(timeout_ms) => tokio::time::timeout(
            std::time::Duration::from_millis(timeout_ms as u64),
            call_future,
        )
        .await
        .unwrap_or_else(|_| Err(upstream_deadline_error())),
        None => call_future.await,
    };
    state
        .metrics
        .observe_tool_duration(&tool_namespace, started.elapsed().as_secs_f64());

    match call_result {
        Ok(result) => {
            state
                .metrics
                .record_tool_call_in(&tool_namespace, ToolCallOutcome::Success);
            let result_json =
                serde_json::to_value(&result).unwrap_or_else(|_| serde_json::json!({}));
            // Per-mapping response ceiling (serialized size, virtual path).
            if let Some(mapping) = &mapping
                && let Some(max_response) = mapping.maximum_response_bytes
                && let Ok(serialized) = serde_json::to_vec(&result_json)
                && serialized.len() > usize::try_from(max_response).unwrap_or(usize::MAX)
            {
                state
                    .metrics
                    .record_tool_error(&tool_namespace, "policy_denied");
                crate::modules::audit::record(
                    &state.pool,
                    Some(caller.user_id),
                    "gateway.tool_executed",
                    Some("connection"),
                    Some(connection.id),
                    serde_json::json!({
                        "tool": upstream_tool, "ok": false, "via": caller.via,
                        "reason": "response_limit"
                    }),
                )
                .await;
                span.record("outcome", "error");
                span.record("error_kind", "policy_denied");
                return DispatchResult::Error(RpcError::tool_execution(
                    "response exceeds the configured size limit for this capability".to_string(),
                ));
            }
            crate::modules::audit::record(
                &state.pool,
                Some(caller.user_id),
                "gateway.tool_executed",
                Some("connection"),
                Some(connection.id),
                serde_json::json!({
                    "tool": upstream_tool, "ok": true, "via": caller.via,
                    "public_name": mapping.as_ref().map(|m| m.public_name.clone()),
                }),
            )
            .await;
            span.record("outcome", "success");
            DispatchResult::Response(rpc_response(
                OutboundResponse::success(id, result_json),
                None,
            ))
        }
        Err(e) => {
            state
                .metrics
                .record_tool_call_in(&tool_namespace, ToolCallOutcome::Error);
            state
                .metrics
                .record_tool_error(&tool_namespace, upstream_error_kind(&e));
            crate::modules::audit::record(
                &state.pool,
                Some(caller.user_id),
                "gateway.tool_executed",
                Some("connection"),
                Some(connection.id),
                serde_json::json!({
                    "tool": upstream_tool, "ok": false, "via": caller.via,
                }),
            )
            .await;
            span.record("outcome", "error");
            span.record("error_kind", upstream_error_kind(&e));
            DispatchResult::Error(RpcError::tool_execution(e.as_message()))
        }
    }
}

/// A per-mapping deadline expiry surfaces exactly like the fixed upstream
/// timeout (same sanitized kind, same metric outcome).
fn upstream_deadline_error()
-> crate::modules::connections::infrastructure::mcp_client::UpstreamError {
    crate::modules::connections::infrastructure::mcp_client::UpstreamError::Timeout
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
