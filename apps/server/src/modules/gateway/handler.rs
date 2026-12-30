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
use crate::modules::gateway::settings::{self, ToolExposure};
use crate::modules::gateway::{codemode, toolsearch};
use crate::modules::jev::BuiltinOutcome;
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

fn metadata_url_for(state: &AppState) -> String {
    let base = state.config.public_mcp_base_url.trim_end_matches('/');
    format!("{base}/.well-known/oauth-protected-resource/mcp")
}

/// 401 with the RFC 6750 + MCP auth-framework challenge: agents discover the
/// protected-resource metadata here and complete the browser-consented OAuth
/// flow instead of pasting static tokens.
fn unauthorized_response(state: &AppState) -> Response {
    let mut response = (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({
            "error": { "code": "unauthorized", "message": "invalid or expired credential" }
        })),
    )
        .into_response();
    let challenge = format!(
        "Bearer resource_metadata=\"{}\", scope=\"mcp\"",
        metadata_url_for(state)
    );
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
    // ---- 1) Origin validation (DNS-rebinding mitigation; 403 per spec).
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if origin.is_some_and(|origin| !origin_allowed(&state, origin)) {
        return StatusCode::FORBIDDEN.into_response();
    }

    // ---- 2) Bearer authentication: static gateway credentials OR client-app
    // OAuth grants (SSO-consented), resolved by prefix then hash lookup.
    let caller = match authenticate(&state, &headers).await {
        Ok(caller) => caller,
        Err(response) => return *response,
    };

    // ---- 3) Per-credential rate limit (keyed by the presented secret's hash).
    if !caller.within_rate_limit(&state) {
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
    // live Mcp-Session-Id bound to the same owner as the presented credential.
    if message.method != "initialize" {
        let valid = session_id_from(&headers)
            .and_then(|sid| state.core.sessions.get(&sid))
            .map(|session| session.owner_user_id == caller.user_id)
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

/// GET /mcp (streamable HTTP SSE stream) — we send no
/// server-initiated protocol messages, but the stream itself must exist:
/// agents like opencode open it after the token exchange and treat a 405 -
/// 200 keepalive stream - as fatal. Unauthenticated callers get the 401
/// OAuth challenge (agents start the flow from it).
pub async fn get_mcp(State(state): State<AppState>, headers: HeaderMap) -> Response {
    // 1) Bearer authentication (oauth challenge on failure).
    let caller = match authenticate(&state, &headers).await {
        Ok(caller) => caller,
        Err(response) => return *response,
    };

    // 2) The stream continues an established session (owner bound);
    //    without one, GET has no protocol meaning.
    let session_ok = session_id_from(&headers)
        .and_then(|sid| state.core.sessions.get(&sid))
        .map(|session| session.owner_user_id == caller.user_id)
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

/// DELETE /mcp — terminate the protocol session. The Mcp-Session-Id is a
/// random secret bound to its owner, so it is itself the capability.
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
#[derive(Debug, Clone)]
pub struct AuthedCaller {
    pub user_id: uuid::Uuid,
    pub via: String,
    /// Rate-limit bucket: the presented secret's hash. `None` for the local user
    /// of a standalone server, whose clients would all share one bucket.
    pub rate_key: Option<String>,
}

impl AuthedCaller {
    fn within_rate_limit(&self, state: &AppState) -> bool {
        self.rate_key
            .as_ref()
            .is_none_or(|key| state.core.rate_limiter.check(key))
    }
}

/// The caller of a /mcp request, or the response that refuses it. A token must be
/// valid; without one only a standalone server answers, as its local user.
async fn authenticate(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<AuthedCaller, Box<Response>> {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let caller = match bearer {
        Some(token) => resolve_caller(state, token)
            .await
            .map_err(|e| Box::new(e.into_response()))?,
        None => state.local_user().map(|user| AuthedCaller {
            user_id: user.user_id,
            via: "local".to_string(),
            rate_key: None,
        }),
    };
    caller.ok_or_else(|| Box::new(unauthorized_response(state)))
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
                rate_key: Some(crate::platform::crypto::hash_token(token)),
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
                rate_key: Some(crate::platform::crypto::hash_token(token)),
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
            let params = message.params.clone();
            let name = params
                .as_ref()
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            match name {
                toolsearch::SEARCH_TOOL => handle_search_tool(&state, caller, id, params).await,
                toolsearch::CALL_TOOL => {
                    handle_call_proxy(&state, caller, id, params, protocol_header).await
                }
                codemode::RUN_CODE => handle_run_code(&state, caller, id, params).await,
                _ => handle_tools_call(&state, caller, id, params, protocol_header).await,
            }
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

    let session_id = state
        .core
        .sessions
        .create(caller.user_id, chosen.to_string());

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
    // Search (ADR-0009) and code (ADR-0010) modes: only the meta tools,
    // never the whole catalog.
    let exposure = match settings::tool_exposure(&state.pool, caller.user_id).await {
        Ok(exposure) => exposure,
        Err(e) => {
            return DispatchResult::Error(RpcError::internal_data(format!(
                "failed to read gateway settings: {e}"
            )));
        }
    };
    if exposure != ToolExposure::Full {
        let servers = match state
            .connections
            .enabled_connection_names(caller.user_id)
            .await
        {
            Ok(names) => names,
            Err(e) => {
                return DispatchResult::Error(RpcError::internal_data(format!(
                    "failed to list connections: {e}"
                )));
            }
        };
        return DispatchResult::Response(rpc_response(
            OutboundResponse::success(
                id,
                serde_json::json!({ "tools": match exposure {
                    ToolExposure::Code => codemode::meta_tool_entries(&servers),
                    _ => toolsearch::meta_tool_entries(&servers),
                } }),
            ),
            None,
        ));
    }

    let entries: Vec<Value> = match state
        .connections
        .gateway_visible_tools(caller.user_id)
        .await
    {
        Ok(tools) => tools
            .iter()
            .map(|tool| {
                // `title` is optional (MCP spec): absent upstream titles must
                // be OMITTED, not serialized as null — strict clients (zod)
                // reject null for an optional string and fail the whole
                // tools/list.
                let mut entry = serde_json::json!({
                    "name": tool.gateway_tool_name,
                    "description": tool.description,
                    "inputSchema": tool.input_schema,
                });
                if let Some(title) = &tool.title {
                    entry["title"] = serde_json::json!(title);
                }
                entry
            })
            .collect(),
        Err(e) => {
            state.metrics.record_tool_call(ToolCallOutcome::Error);
            return DispatchResult::Error(RpcError::internal_data(format!(
                "failed to aggregate tools: {e}"
            )));
        }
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
    match execute_tool(state, caller, requested_name, arguments).await {
        Ok(result) => {
            DispatchResult::Response(rpc_response(OutboundResponse::success(id, result), None))
        }
        Err(error) => DispatchResult::Error(error),
    }
}

/// Runs one tool of the caller's catalog and returns its MCP result. Shared
/// by tools/call and code mode (ADR-0010), so ownership resolution,
/// credentials, audit, metrics and spans are identical for both.
async fn execute_tool(
    state: &AppState,
    caller: &AuthedCaller,
    requested_name: &str,
    arguments: Option<serde_json::Map<String, Value>>,
) -> Result<Value, RpcError> {
    // Resolve the namespaced tool strictly within the caller's own connections.
    let (connection, upstream_tool) = match state
        .connections
        .resolve_gateway_tool(caller.user_id, requested_name)
        .await
    {
        Ok(Some(pair)) => (pair.0, pair.1),
        Ok(None) => {
            state.metrics.record_tool_call(ToolCallOutcome::Rejected);
            state.metrics.record_tool_error(
                crate::platform::metrics::UNRESOLVED_NAMESPACE,
                "unknown_tool",
            );
            return Err(RpcError::tool_execution(format!(
                "unknown tool: {requested_name}"
            )));
        }
        Err(_) => {
            state.metrics.record_tool_call(ToolCallOutcome::Rejected);
            state.metrics.record_tool_error(
                crate::platform::metrics::UNRESOLVED_NAMESPACE,
                "resolution_failed",
            );
            return Err(RpcError::internal_data(format!(
                "tool resolution failed: {requested_name}"
            )));
        }
    };

    // Bounded telemetry namespace: the connection slug — never the raw tool
    // name, ids, or call arguments (PLAN §7/§15). Unbounded keys do not exist.
    let tool_namespace = crate::modules::connections::domain::sanitize_tool_part(&connection.slug);
    let span = crate::platform::telemetry::tool_execution_span(&tool_namespace, &upstream_tool);

    let bearer = match state.connections.upstream_bearer(&connection).await {
        Ok(bearer) => bearer,
        Err(_) => {
            state
                .metrics
                .record_tool_call_in(&tool_namespace, ToolCallOutcome::Error);
            state
                .metrics
                .record_tool_error(&tool_namespace, "credentials_unavailable");
            return Err(RpcError::tool_execution(
                "failed to resolve upstream credential".to_string(),
            ));
        }
    };

    // Builtin tools execute inside this build: no MCP session, no outbound
    // call to connection.server_url. The caller's own credential vault
    // provides the provider API key.
    if connection.transport_type == crate::modules::jev::TRANSPORT_BUILTIN {
        return handle_builtin_call(
            state,
            caller,
            connection,
            upstream_tool,
            bearer,
            arguments,
            tool_namespace,
            span,
        )
        .await;
    }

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
            return Err(RpcError::tool_execution(format!(
                "upstream connection failed: {}",
                e.as_message()
            )));
        }
    };

    let started = std::time::Instant::now();
    let call_result = state
        .connections
        .upstream()
        .call_tool(&service, &upstream_tool, arguments)
        .instrument(span.clone())
        .await;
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
            crate::modules::audit::record(
                &state.pool,
                Some(caller.user_id),
                "gateway.tool_executed",
                Some("connection"),
                Some(connection.id),
                serde_json::json!({
                    "tool": upstream_tool, "ok": true, "via": caller.via,
                    "public_name": null,
                }),
            )
            .await;
            span.record("outcome", "success");
            Ok(result_json)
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
            Err(RpcError::tool_execution(e.as_message()))
        }
    }
}

/// In-band tool result (MCP convention): the model reads `text`, and
/// `is_error` marks a failed call without a protocol error.
fn text_result(id: Option<IdValue>, text: String, is_error: bool) -> DispatchResult {
    DispatchResult::Response(rpc_response(
        OutboundResponse::success(
            id,
            serde_json::json!({
                "content": [{ "type": "text", "text": text }],
                "isError": is_error,
            }),
        ),
        None,
    ))
}

/// gateos__search_tools: ranks the caller's own catalog (cached per user).
async fn handle_search_tool(
    state: &AppState,
    caller: &AuthedCaller,
    id: Option<IdValue>,
    params: Option<Value>,
) -> DispatchResult {
    let arguments = params.as_ref().and_then(|p| p.get("arguments"));
    let query = arguments
        .and_then(|a| a.get("query"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if query.is_empty() {
        return text_result(id, "query is required".into(), true);
    }
    let limit = arguments
        .and_then(|a| a.get("limit"))
        .and_then(Value::as_u64)
        .map_or(toolsearch::DEFAULT_LIMIT, |n| {
            (n as usize).clamp(1, toolsearch::MAX_LIMIT)
        });

    let catalog = match state.core.catalog_cache.get(caller.user_id) {
        Some(catalog) => catalog,
        None => match state
            .connections
            .gateway_visible_tools(caller.user_id)
            .await
        {
            Ok(tools) => state.core.catalog_cache.put(caller.user_id, tools),
            Err(e) => {
                state
                    .metrics
                    .record_tool_call_in(toolsearch::RESERVED_SLUG, ToolCallOutcome::Error);
                return DispatchResult::Error(RpcError::internal_data(format!(
                    "failed to aggregate tools: {e}"
                )));
            }
        },
    };

    let mut servers: Vec<String> = catalog.iter().map(|t| t.connection_name.clone()).collect();
    servers.dedup();
    let (matches, total) = toolsearch::search(&catalog, query, limit);
    // Code mode answers with TypeScript declarations to call from a program.
    let code_mode = matches!(
        settings::tool_exposure(&state.pool, caller.user_id).await,
        Ok(ToolExposure::Code)
    );
    let text = if code_mode {
        codemode::search_result(&matches, total, &servers)
    } else {
        let body = toolsearch::search_result(&matches, total, &servers);
        serde_json::to_string_pretty(&body).unwrap_or_else(|_| "{}".into())
    };
    state
        .metrics
        .record_tool_call_in(toolsearch::RESERVED_SLUG, ToolCallOutcome::Success);
    text_result(id, text, false)
}

/// gateos__run_code (ADR-0010): runs the caller's program in the sandbox.
/// Every tool call the program makes counts against the caller's rate limit
/// and runs through `execute_tool`, like a direct tools/call.
async fn handle_run_code(
    state: &AppState,
    caller: &AuthedCaller,
    id: Option<IdValue>,
    params: Option<Value>,
) -> DispatchResult {
    let arguments = params.as_ref().and_then(|p| p.get("arguments"));
    let code = arguments
        .and_then(|a| a.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if code.trim().is_empty() {
        return text_result(id, "code is required".into(), true);
    }
    let named = match codemode::named_tools(arguments) {
        Ok(named) => named,
        Err(why) => return text_result(id, why, true),
    };

    let deadline = tokio::time::Instant::now() + codemode::MAX_RUN_TIME;
    let (calls, mut requests) = tokio::sync::mpsc::channel::<codemode::ToolRequest>(1);
    let mut run = tokio::task::spawn_blocking(move || {
        codemode::run_blocking(&code, calls, codemode::MAX_RUN_TIME)
    });
    let outcome = loop {
        tokio::select! {
            joined = &mut run => break joined.unwrap_or_else(|e| codemode::RunOutcome {
                error: Some(format!("the program stopped unexpectedly: {e}")),
                ..Default::default()
            }),
            Some(request) = requests.recv() => {
                let answer = if let Some(why) = codemode::not_named(named.as_deref(), &request.name) {
                    Err(why)
                } else if !caller.within_rate_limit(state) {
                    Err("rate limited: too many tool calls this minute".to_string())
                } else {
                    let arguments = request.arguments.as_object().cloned();
                    match tokio::time::timeout_at(
                        deadline,
                        execute_tool(state, caller, &request.name, arguments),
                    )
                    .await
                    {
                        Ok(Ok(result)) => codemode::script_value(&result),
                        Ok(Err(error)) => Err(rpc_error_text(&error)),
                        Err(_) => Err(format!(
                            "stopped after {} s",
                            codemode::MAX_RUN_TIME.as_secs()
                        )),
                    }
                };
                let _ = request.reply.send(answer);
            }
        }
    };

    state.metrics.record_tool_call_in(
        toolsearch::RESERVED_SLUG,
        if outcome.error.is_none() {
            ToolCallOutcome::Success
        } else {
            ToolCallOutcome::Error
        },
    );
    text_result(id, outcome.to_text(), outcome.error.is_some())
}

/// An RpcError as one line for a program: the message, and its data if any.
fn rpc_error_text(error: &RpcError) -> String {
    match error.data.as_ref().and_then(Value::as_str) {
        Some(data) => format!("{}: {data}", error.message),
        None => error.message.clone(),
    }
}

/// gateos__call_tool: unwraps {name, arguments} and runs the ordinary
/// tools/call path, so ownership checks, audit and metrics are identical to a
/// direct call.
async fn handle_call_proxy(
    state: &AppState,
    caller: &AuthedCaller,
    id: Option<IdValue>,
    params: Option<Value>,
    protocol_header: Option<&str>,
) -> DispatchResult {
    let arguments = params.as_ref().and_then(|p| p.get("arguments"));
    let name = arguments
        .and_then(|a| a.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if name.is_empty() {
        return text_result(id, "name is required".into(), true);
    }
    if toolsearch::is_meta_tool(name) {
        return text_result(
            id,
            format!("{name} cannot be called through {}", toolsearch::CALL_TOOL),
            true,
        );
    }
    let inner_arguments = arguments
        .and_then(|a| a.get("arguments"))
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let inner = serde_json::json!({ "name": name, "arguments": inner_arguments });
    handle_tools_call(state, caller, id, Some(inner), protocol_header).await
}

/// Executes a builtin jev tool for the caller. Failures follow the MCP
/// in-band convention: the model receives isError=true tool output instead
/// of a protocol error, which matches how external upstream tool errors are
/// surfaced when the upstream server reports them in-band.
#[allow(clippy::too_many_arguments)]
async fn handle_builtin_call(
    state: &AppState,
    caller: &AuthedCaller,
    connection: crate::modules::connections::domain::Connection,
    tool_name: String,
    api_key: Option<String>,
    arguments: Option<serde_json::Map<String, Value>>,
    tool_namespace: String,
    span: tracing::Span,
) -> Result<Value, RpcError> {
    let builtin_error = |error_kind: &'static str, message: String| {
        state
            .metrics
            .record_tool_call_in(&tool_namespace, ToolCallOutcome::Error);
        state.metrics.record_tool_error(&tool_namespace, error_kind);
        span.record("outcome", "error");
        span.record("error_kind", error_kind);
        RpcError::tool_execution(message)
    };

    let api_key = match api_key {
        Some(key) => key,
        None => {
            return Err(builtin_error(
                "credentials_unavailable",
                "builtin server requires an API key credential (auth_type bearer)".into(),
            ));
        }
    };

    let started = std::time::Instant::now();
    let outcome = state
        .jev
        .call(&api_key, &tool_name, arguments.as_ref())
        .instrument(span.clone())
        .await;
    state
        .metrics
        .observe_tool_duration(&tool_namespace, started.elapsed().as_secs_f64());

    let (ok, result_json) = match outcome {
        BuiltinOutcome::Ok(output) => {
            let text = serde_json::to_string_pretty(&output).unwrap_or_else(|_| "{}".into());
            (
                true,
                serde_json::json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": false,
                }),
            )
        }
        BuiltinOutcome::Failed(message) => (
            false,
            serde_json::json!({
                "content": [{ "type": "text", "text": message }],
                "isError": true,
            }),
        ),
    };

    state.metrics.record_tool_call_in(
        &tool_namespace,
        if ok {
            ToolCallOutcome::Success
        } else {
            ToolCallOutcome::Error
        },
    );
    if !ok {
        state.metrics.record_tool_error(&tool_namespace, "jev_call");
    }
    crate::modules::audit::record(
        &state.pool,
        Some(caller.user_id),
        "gateway.tool_executed",
        Some("connection"),
        Some(connection.id),
        serde_json::json!({ "tool": tool_name, "ok": ok, "via": caller.via }),
    )
    .await;
    span.record("outcome", if ok { "success" } else { "error" });
    Ok(result_json)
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
