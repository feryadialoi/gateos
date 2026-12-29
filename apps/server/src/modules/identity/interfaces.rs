//! Identity HTTP interfaces: auth routes, /api/v1/me, and the authentication
//! extractor used by every protected route across modules.

use crate::platform::peer_ip::PeerIp;
use axum::extract::{FromRequestParts, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Json, http::request::Parts};
use axum_extra::extract::cookie::{Cookie, SameSite};
use serde::Deserialize;

use crate::app_state::AppState;
use crate::modules::identity::application::{LoginOutcome, PendingLogin};
use crate::platform::ApiError;

pub const SESSION_COOKIE: &str = "go_session";
pub const FLOW_COOKIE: &str = "go_oauth";

/// Extractor resolving the authenticated principal from the session cookie
/// (browser) or an `Authorization: Bearer` session token (TUI, see ADR-0008).
/// Any protected route simply adds `user: AuthUser` to its arguments.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user_id: uuid::Uuid,
    pub email: String,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if let Some(user) = state.local_user() {
            return Ok(user.clone());
        }
        let token = match session_token_from_headers(&parts.headers) {
            Some(t) => t,
            None => return Err(ApiError::unauthorized()),
        };

        let user = state.identity.current_user(&token).await?;
        match user {
            Some(user) => Ok(AuthUser {
                user_id: user.id,
                email: user.email,
            }),
            None => Err(ApiError::unauthorized()),
        }
    }
}

/// The raw session token of a request: the `go_session` cookie first, then an
/// `Authorization: Bearer` header. Both resolve against `browser_sessions`;
/// a gateway credential (`go_...`) never matches there.
fn session_token_from_headers(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(find_session_cookie)
        .or_else(|| {
            headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
        })
}

fn find_session_cookie(header_value: &str) -> Option<String> {
    for pair in header_value.split(';') {
        let pair = pair.trim();
        if let Some(rest) = pair.strip_prefix(SESSION_COOKIE) {
            let rest = rest.strip_prefix('=')?;
            let value = rest.trim().trim_matches('"');
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

#[derive(Deserialize)]
pub struct StartLoginQuery {
    next: Option<String>,
}

/// GET /auth/google/login — creates the flow and redirects to Google.
pub async fn start_google_login(
    State(state): State<AppState>,
    peer: PeerIp,
    Query(q): Query<StartLoginQuery>,
) -> Result<Response, ApiError> {
    if !state.auth_limiter.check(&peer.0.to_string()) {
        return Err(ApiError::rate_limited());
    }
    let svc = &state.identity;
    let PendingLogin {
        flow_cookie,
        authorization_url,
    } = svc.start_login(q.next.as_deref()).await?;

    let mut flow_cookie_builder = Cookie::build((FLOW_COOKIE, flow_cookie))
        .path("/auth")
        .http_only(true)
        .same_site(SameSite::Lax)
        .max_age(time::Duration::new(600, 0));
    if !state.config.is_dev() {
        flow_cookie_builder = flow_cookie_builder.secure(true);
    }

    let mut response = Redirect::to(authorization_url.as_str()).into_response();
    append_cookie(&mut response, flow_cookie_builder.build());
    Ok(response)
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// GET /auth/google/callback — completes the flow, issues the session cookie,
/// redirects to the dashboard.
pub async fn google_callback(
    State(state): State<AppState>,
    peer: PeerIp,
    Query(q): Query<CallbackQuery>,
    parts_headers: axum::http::HeaderMap,
) -> Response {
    if !state.auth_limiter.check(&peer.0.to_string()) {
        return Redirect::to(state.identity.failure_redirect("rate_limited").as_str())
            .into_response();
    }
    let flow_cookie = parts_headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(find_flow_cookie);

    let user_agent = parts_headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok());

    let svc = &state.identity;
    match svc
        .complete_login(
            flow_cookie.as_deref(),
            q.state.as_deref(),
            q.code.as_deref(),
            user_agent,
            q.error.as_deref(),
        )
        .await
    {
        Ok(LoginOutcome {
            session_token,
            redirect_to,
        }) => {
            let mut response = Redirect::to(redirect_to.as_str()).into_response();
            let mut cookie = Cookie::build((SESSION_COOKIE, session_token))
                .path("/")
                .http_only(true)
                .same_site(SameSite::Lax)
                .max_age(time::Duration::new(
                    state.config.session_ttl.as_secs() as i64,
                    0,
                ));
            if !state.config.is_dev() {
                cookie = cookie.secure(true);
            }
            append_cookie(&mut response, cookie.build());
            // Clear the flow cookie (expired purpose).
            let clear = Cookie::build((FLOW_COOKIE, ""))
                .path("/auth")
                .http_only(true)
                .max_age(time::Duration::new(0, 0));
            append_cookie(&mut response, clear.build());
            response
        }
        Err(e) => {
            tracing::warn!(error = %e, "login failed");
            Redirect::to(svc.failure_redirect("auth_failed").as_str()).into_response()
        }
    }
}

/// POST /auth/logout — revokes the current session.
pub async fn logout(
    State(state): State<AppState>,
    user: AuthUser,
    headers: axum::http::HeaderMap,
) -> Result<Response, ApiError> {
    let token = session_token_from_headers(&headers).unwrap_or_default();

    state.identity.logout(&token, user.user_id).await?;

    let mut response = (axum::http::StatusCode::NO_CONTENT, ()).into_response();
    let clear = Cookie::build((SESSION_COOKIE, ""))
        .path("/")
        .http_only(true)
        .max_age(time::Duration::new(0, 0));
    append_cookie(&mut response, clear.build());
    Ok(response)
}

#[derive(serde::Serialize)]
pub struct Me {
    #[serde(flatten)]
    user: crate::modules::identity::domain::User,
    /// Whether this server runs without sign-in (ADR-0012).
    standalone: bool,
}

/// GET /api/v1/me
pub async fn me(State(state): State<AppState>, user: AuthUser) -> Result<Json<Me>, ApiError> {
    let user = state
        .identity
        .current_user_by_id(user.user_id)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    Ok(Json(Me {
        user,
        standalone: state.local_user().is_some(),
    }))
}

/// DELETE /api/v1/me/sessions — "sign out everywhere".
pub async fn revoke_all_sessions(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<axum::http::StatusCode, ApiError> {
    state.identity.revoke_all_sessions(user.user_id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/auth/google/login", axum::routing::get(start_google_login))
        .route("/auth/google/callback", axum::routing::get(google_callback))
        .route("/auth/logout", axum::routing::post(logout))
        .route("/api/v1/me", axum::routing::get(me))
        .route(
            "/api/v1/me/sessions",
            axum::routing::delete(revoke_all_sessions),
        )
        .route(
            "/auth/cli/authorize",
            axum::routing::get(cli_authorize_page).post(cli_authorize_approve),
        )
        .route("/auth/cli/token", axum::routing::post(cli_token))
}

fn append_cookie(response: &mut Response, cookie: Cookie<'static>) {
    response.headers_mut().append(
        axum::http::header::SET_COOKIE,
        cookie.to_string().parse().expect("valid cookie header"),
    );
}

fn find_flow_cookie(header_value: &str) -> Option<String> {
    for pair in header_value.split(';') {
        let pair = pair.trim();
        if let Some(rest) = pair.strip_prefix(FLOW_COOKIE) {
            let rest = rest.strip_prefix('=')?;
            let value = rest.trim().trim_matches('"');
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// CLI (TUI) loopback login (ADR-0008)
// ---------------------------------------------------------------------------

/// Parameters the TUI puts on the authorize URL and the confirm form echoes.
#[derive(Deserialize)]
pub struct CliAuthorizeParams {
    port: Option<u16>,
    code_challenge: Option<String>,
    state: Option<String>,
}

/// Validated form of [`CliAuthorizeParams`].
struct CliRequest {
    port: u16,
    code_challenge: String,
    state: String,
}

impl CliAuthorizeParams {
    fn validate(self) -> Option<CliRequest> {
        use crate::modules::identity::application::is_pkce_challenge;
        let port = self.port.filter(|p| *p >= 1024)?;
        let code_challenge = self.code_challenge.filter(|c| is_pkce_challenge(c))?;
        let state = self.state.filter(|s| is_cli_state(s))?;
        Some(CliRequest {
            port,
            code_challenge,
            state,
        })
    }
}

/// 16..=128 chars of `[A-Za-z0-9_-]`; safe to echo into HTML attributes and URLs.
fn is_cli_state(s: &str) -> bool {
    (16..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// GET /auth/cli/authorize: signed out: bounce through Google sign-in and come
/// back here; signed in: render the confirmation page.
pub async fn cli_authorize_page(
    State(state): State<AppState>,
    Query(params): Query<CliAuthorizeParams>,
    headers: axum::http::HeaderMap,
) -> Response {
    let Some(req) = params.validate() else {
        return cli_html(
            axum::http::StatusCode::BAD_REQUEST,
            "Invalid TUI login request",
            "<p>This link is malformed. Run <code>gateos login</code> again.</p>",
        );
    };

    let user = match session_token_from_headers(&headers) {
        Some(token) => match state.identity.current_user(&token).await {
            Ok(user) => user,
            Err(e) => return ApiError::from(e).into_response(),
        },
        None => None,
    };

    let Some(user) = user else {
        let back = format!(
            "/auth/cli/authorize?port={}&code_challenge={}&state={}",
            req.port, req.code_challenge, req.state
        );
        let mut login = url::Url::parse("http://placeholder/auth/google/login").expect("static");
        login.query_pairs_mut().append_pair("next", &back);
        let target = format!("{}?{}", login.path(), login.query().unwrap_or_default());
        return Redirect::to(&target).into_response();
    };

    let body = format!(
        r#"<p>Signed in as <strong>{email}</strong>.</p>
<p>The GateOS CLI on this computer (listening on port {port}) is asking to sign in to your account.
Only approve if you just ran <code>gateos login</code> or <code>gateos tui</code>.</p>
<form method="post" action="/auth/cli/authorize">
  <input type="hidden" name="port" value="{port}">
  <input type="hidden" name="code_challenge" value="{challenge}">
  <input type="hidden" name="state" value="{st}">
  <button type="submit">Authorize CLI</button>
  <a href="/dashboard">Cancel</a>
</form>"#,
        email = html_escape(&user.email),
        port = req.port,
        challenge = req.code_challenge,
        st = req.state,
    );
    cli_html(axum::http::StatusCode::OK, "Authorize GateOS CLI", &body)
}

/// POST /auth/cli/authorize: the confirm form. The SameSite=Lax session cookie
/// is not sent on cross-site POSTs, so a forged form cannot approve.
pub async fn cli_authorize_approve(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Form(params): axum::Form<CliAuthorizeParams>,
) -> Result<Response, ApiError> {
    let req = params
        .validate()
        .ok_or_else(|| ApiError::validation("invalid TUI login request"))?;
    let code = state
        .identity
        .issue_cli_code(user.user_id, &req.code_challenge)
        .await?;

    // Loopback only: the redirect host is fixed, the caller picks just the port.
    let mut target =
        url::Url::parse(&format!("http://127.0.0.1:{}/callback", req.port)).expect("loopback url");
    target
        .query_pairs_mut()
        .append_pair("code", &code)
        .append_pair("state", &req.state);
    Ok(Redirect::to(target.as_str()).into_response())
}

#[derive(Deserialize)]
pub struct CliTokenRequest {
    code: String,
    code_verifier: String,
}

#[derive(serde::Serialize)]
pub struct CliTokenResponse {
    session_token: String,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    expires_at: time::OffsetDateTime,
}

/// POST /auth/cli/token: exchanges the one-time code + PKCE verifier for a
/// session token (returned once; the TUI stores it in the OS keychain).
pub async fn cli_token(
    State(state): State<AppState>,
    peer: PeerIp,
    headers: axum::http::HeaderMap,
    Json(body): Json<CliTokenRequest>,
) -> Result<Response, ApiError> {
    if !state.auth_limiter.check(&peer.0.to_string()) {
        return Err(ApiError::rate_limited());
    }
    let user_agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok());
    let login = state
        .identity
        .exchange_cli_code(&body.code, &body.code_verifier, user_agent)
        .await?;
    let mut response = Json(CliTokenResponse {
        session_token: login.session_token,
        expires_at: login.expires_at,
    })
    .into_response();
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

fn cli_html(status: axum::http::StatusCode, title: &str, body: &str) -> Response {
    let page = format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
  :root {{ color-scheme: light dark; }}
  body {{ font-family: system-ui, sans-serif; max-width: 32rem; margin: 4rem auto; padding: 0 1rem; line-height: 1.5; }}
  button {{ font: inherit; padding: .5rem 1rem; border-radius: .375rem; border: 0; background: #2563eb; color: #fff; cursor: pointer; }}
  a {{ margin-left: 1rem; }}
  code {{ font-size: .9em; }}
</style></head>
<body><h1>{title}</h1>{body}</body></html>"#
    );
    (
        status,
        [
            (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (axum::http::header::CACHE_CONTROL, "no-store"),
        ],
        page,
    )
        .into_response()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
