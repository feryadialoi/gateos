//! Typed client for the GateOS management API (`docs/contracts/openapi.yaml`).
//! Authenticates with a session token as `Authorization: Bearer` (ADR-0008).

use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Debug, Clone)]
pub enum ApiError {
    /// 401: the session is missing, expired or revoked.
    Unauthorized,
    /// Any other non-2xx response, with the contract's error message.
    Http { status: u16, message: String },
    /// Transport failure (server down, DNS, TLS) or an undecodable body.
    Network(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized => write!(f, "session expired or revoked: run `gateos login`"),
            Self::Http { status, message } => write!(f, "HTTP {status}: {message}"),
            Self::Network(e) => write!(f, "network error: {e}"),
        }
    }
}

impl std::error::Error for ApiError {}

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    pub email: String,
    pub display_name: String,
    /// The server runs without sign-in (ADR-0012).
    #[serde(default)]
    pub standalone: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Connection {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub server_url: String,
    pub transport_type: String,
    pub auth_type: String,
    pub enabled: bool,
    #[serde(default)]
    pub has_credential: bool,
    pub slug: String,
    #[serde(default)]
    pub last_test_at: Option<String>,
    #[serde(default)]
    pub last_test_ok: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub protocol_version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TestError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TestResult {
    pub ok: bool,
    #[serde(default)]
    pub latency_ms: Option<u64>,
    #[serde(default)]
    pub server_info: Option<ServerInfo>,
    #[serde(default)]
    pub error: Option<TestError>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SnapshotTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CapabilitySnapshot {
    #[serde(default)]
    pub tools: Vec<SnapshotTool>,
    #[serde(default)]
    pub captured_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GatewayCredential {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub last_used_at: Option<String>,
    pub revoked: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GatewayCredentialCreated {
    #[serde(flatten)]
    pub credential: GatewayCredential,
    pub token: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NamespacedTool {
    pub gateway_tool_name: String,
    #[serde(default)]
    pub connection_name: Option<String>,
    pub connection_slug: String,
    pub tool_name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub input_schema: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuditEvent {
    pub action: String,
    #[serde(default)]
    pub resource_id: Option<String>,
    #[serde(default)]
    pub resource_type: Option<String>,
    #[serde(default)]
    pub detail: serde_json::Value,
    pub created_at: String,
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Deserialize)]
struct ErrorDetail {
    message: String,
}

/// Per-user gateway settings (ADR-0009). `tool_exposure` is `full`, `search` or `code` (ADR-0010).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewaySettings {
    pub tool_exposure: String,
}

#[derive(Serialize)]
struct NewCredential<'a> {
    name: &'a str,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: url::Url,
    /// `None` for a standalone server, which has no sign-in.
    token: Option<String>,
}

impl Client {
    pub fn new(base: url::Url, token: Option<String>) -> Self {
        Self {
            http: http_client(),
            base,
            token,
        }
    }

    pub fn base(&self) -> &url::Url {
        &self.base
    }

    async fn send<T: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> ApiResult<T> {
        let response = self.raw(method, path, body).await?;
        response
            .json::<T>()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))
    }

    async fn raw(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> ApiResult<reqwest::Response> {
        let url = self
            .base
            .join(path)
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let mut request = self.http.request(method, url);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        check(response).await
    }

    pub async fn me(&self) -> ApiResult<User> {
        self.send(reqwest::Method::GET, "/api/v1/me", None).await
    }

    pub async fn connections(&self) -> ApiResult<Vec<Connection>> {
        let items: Items<Connection> = self
            .send(reqwest::Method::GET, "/api/v1/connections", None)
            .await?;
        Ok(items.items)
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> ApiResult<Connection> {
        let action = if enabled { "enable" } else { "disable" };
        self.send(
            reqwest::Method::POST,
            &format!("/api/v1/connections/{id}/{action}"),
            None,
        )
        .await
    }

    pub async fn test_connection(&self, id: &str) -> ApiResult<TestResult> {
        self.send(
            reqwest::Method::POST,
            &format!("/api/v1/connections/{id}/test"),
            None,
        )
        .await
    }

    pub async fn refresh_connection(&self, id: &str) -> ApiResult<CapabilitySnapshot> {
        self.send(
            reqwest::Method::POST,
            &format!("/api/v1/connections/{id}/refresh"),
            None,
        )
        .await
    }

    pub async fn capabilities(&self, id: &str) -> ApiResult<CapabilitySnapshot> {
        self.send(
            reqwest::Method::GET,
            &format!("/api/v1/connections/{id}/capabilities"),
            None,
        )
        .await
    }

    pub async fn tools(&self) -> ApiResult<Vec<NamespacedTool>> {
        let items: Items<NamespacedTool> = self
            .send(reqwest::Method::GET, "/api/v1/tools", None)
            .await?;
        Ok(items.items)
    }

    pub async fn credentials(&self) -> ApiResult<Vec<GatewayCredential>> {
        let items: Items<GatewayCredential> = self
            .send(reqwest::Method::GET, "/api/v1/gateway/credentials", None)
            .await?;
        Ok(items.items)
    }

    pub async fn create_credential(&self, name: &str) -> ApiResult<GatewayCredentialCreated> {
        let body = serde_json::to_value(NewCredential { name }).expect("serializable");
        self.send(
            reqwest::Method::POST,
            "/api/v1/gateway/credentials",
            Some(body),
        )
        .await
    }

    pub async fn revoke_credential(&self, id: &str) -> ApiResult<()> {
        self.raw(
            reqwest::Method::DELETE,
            &format!("/api/v1/gateway/credentials/{id}"),
            None,
        )
        .await?;
        Ok(())
    }

    pub async fn gateway_settings(&self) -> ApiResult<GatewaySettings> {
        self.send(reqwest::Method::GET, "/api/v1/me/gateway-settings", None)
            .await
    }

    pub async fn set_tool_exposure(&self, tool_exposure: &str) -> ApiResult<GatewaySettings> {
        let body = serde_json::json!({ "tool_exposure": tool_exposure });
        self.send(
            reqwest::Method::PUT,
            "/api/v1/me/gateway-settings",
            Some(body),
        )
        .await
    }

    pub async fn activity(&self, limit: u32) -> ApiResult<Vec<AuditEvent>> {
        let items: Items<AuditEvent> = self
            .send(
                reqwest::Method::GET,
                &format!("/api/v1/activity?limit={limit}"),
                None,
            )
            .await?;
        Ok(items.items)
    }

    /// Revokes this session server-side (POST /auth/logout).
    pub async fn logout(&self) -> ApiResult<()> {
        self.raw(reqwest::Method::POST, "/auth/logout", None)
            .await?;
        Ok(())
    }
}

/// Whether a standalone server answers at `base`: only that one tells who the
/// user is without a token (ADR-0012).
pub async fn is_standalone(base: &url::Url) -> bool {
    let Ok(url) = base.join("/api/v1/me") else {
        return false;
    };
    let request = http_client()
        .get(url)
        .timeout(std::time::Duration::from_secs(5));
    match request.send().await {
        Ok(response) if response.status().is_success() => {
            response.json::<User>().await.is_ok_and(|me| me.standalone)
        }
        _ => false,
    }
}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("gateos/", env!("CARGO_PKG_VERSION")))
        // Connection tests and refreshes dial upstreams; give them room.
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("http client")
}

async fn check(response: reqwest::Response) -> ApiResult<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(ApiError::Unauthorized);
    }
    let text = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<ErrorBody>(&text)
        .map(|b| b.error.message)
        .unwrap_or_else(|_| text.chars().take(200).collect());
    Err(ApiError::Http {
        status: status.as_u16(),
        message,
    })
}
