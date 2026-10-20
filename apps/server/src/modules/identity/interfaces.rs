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

pub const SESSION_COOKIE: &str = "sg_session";
pub const FLOW_COOKIE: &str = "sg_oauth";

/// Extractor resolving the authenticated principal from the session cookie.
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
        let cookie = parts
            .headers
            .get(axum::http::header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(find_session_cookie);

        let token = match cookie {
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
    let token = headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(find_session_cookie)
        .unwrap_or_default();

    state.identity.logout(&token, user.user_id).await?;

    let mut response = (axum::http::StatusCode::NO_CONTENT, ()).into_response();
    let clear = Cookie::build((SESSION_COOKIE, ""))
        .path("/")
        .http_only(true)
        .max_age(time::Duration::new(0, 0));
    append_cookie(&mut response, clear.build());
    Ok(response)
}

/// GET /api/v1/me
pub async fn me(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<crate::modules::identity::domain::User>, ApiError> {
    let profile = state
        .identity
        .current_user_by_id(user.user_id)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    Ok(Json(profile))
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
