//! HTTP client for TypeSafe's System One evaluation API (`POST /v1/systemone`
//! and `GET /v1/models`), the same wire contract the standalone jev-mcp
//! binary speaks. Wire shapes come from the API reference
//! (https://docs.typesafe.ai/api.md); field names are never guessed.
//!
//! Retry policy mirrors the reference client: 429/529/5xx and network or
//! timeout failures retry up to twice, honoring `Retry-After` when sent,
//! else full-jitter exponential backoff. Auth/validation failures (4xx)
//! surface immediately; a 200 that does not parse is never retried.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Map, Value};

/// Documented base URL; overridable via GATEOS_TYPESAFE_BASE_URL.
pub const DEFAULT_BASE_URL: &str = "https://api.typesafe.ai";
/// Documented flagship model alias (https://docs.typesafe.ai/models).
pub const DEFAULT_MODEL: &str = "jev-latest";

const ENDPOINT: &str = "/v1/systemone";
const MODELS_ENDPOINT: &str = "/v1/models";
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RETRIES: u32 = 2;
const RETRY_BASE_DELAY: Duration = Duration::from_millis(500);
const RETRY_MAX_DELAY: Duration = Duration::from_secs(8);
const MAX_RETRY_AFTER_SECS: u64 = 300;
const MAX_RESPONSE_BYTES: usize = 10 << 20; // provider response bound

#[derive(Debug)]
pub struct JevError {
    /// HTTP status of the last attempt; None for network/timeout failures.
    status: Option<u16>,
    /// `Retry-After` seconds from the provider, when sent.
    retry_after: Option<u64>,
    /// Displayable message, safe for the calling model: never echoes the API
    /// key or a raw provider body beyond a short excerpt.
    message: String,
}

impl JevError {
    /// Terminal failure kinds that a fresh attempt could change.
    fn retryable(&self) -> bool {
        matches!(
            ErrorKind::from(self.status),
            ErrorKind::RateLimited | ErrorKind::Overloaded | ErrorKind::Server | ErrorKind::Network
        )
    }

    fn timeout() -> Self {
        Self {
            status: None,
            retry_after: None,
            message: "the provider did not respond in time".into(),
        }
    }

    fn from_status(status: u16, retry_after: Option<u64>, body: &[u8]) -> Self {
        let message = match ErrorKind::from(Some(status)) {
            ErrorKind::RateLimited => "the provider is rate limiting this API key (429)".into(),
            ErrorKind::Overloaded => "provider overloaded (529)".into(),
            ErrorKind::Auth => format!("the provider rejected the credential ({status})"),
            _ => format!("provider error ({status}): {}", excerpt(body, 200)),
        };
        Self {
            status: Some(status),
            retry_after,
            message,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErrorKind {
    RateLimited, // 429
    Overloaded,  // 529 (TypeSafe-specific)
    Server,      // other 5xx
    Auth,        // 401/403
    Validation,  // other 4xx — fixing the request is the only remedy
    Network,     // DNS/connect/read failures and timeouts (no status)
}

impl ErrorKind {
    fn from(status: Option<u16>) -> Self {
        match status {
            Some(429) => Self::RateLimited,
            Some(529) => Self::Overloaded,
            Some(500..=599) => Self::Server,
            Some(401 | 403) => Self::Auth,
            Some(_) => Self::Validation,
            None => Self::Network,
        }
    }
}

impl std::fmt::Display for JevError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn malformed(message: impl Into<String>) -> JevError {
    JevError {
        status: Some(200),
        retry_after: None,
        message: message.into(),
    }
}

/// Bounded, credential-free excerpt of a provider body for error messages.
fn excerpt(body: &[u8], max: usize) -> String {
    let text = String::from_utf8_lossy(&body[..body.len().min(max * 4)]);
    let trimmed = text.trim_end();
    if trimmed.chars().count() <= max {
        trimmed.to_owned()
    } else {
        trimmed.chars().take(max).collect()
    }
}

/// A typed System One question. Instructions and criteria are forwarded
/// verbatim per the docs: instructions are string | object; criteria are an
/// object for noul ({true, false}) and choice (name → optional description)
/// questions, an array for score questions (ordered level descriptions).
pub struct Question {
    pub kind: QuestionKind,
    pub instructions: Value,
    pub criteria: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionKind {
    Noul,
    Choice,
    Score,
}

impl QuestionKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Noul => "noul",
            Self::Choice => "choice",
            Self::Score => "score",
        }
    }
}

impl serde::Serialize for Question {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("type", self.kind.as_str())?;
        map.serialize_entry("instructions", &self.instructions)?;
        if let Some(criteria) = &self.criteria {
            map.serialize_entry("criteria", criteria)?;
        }
        map.end()
    }
}

/// State plus named questions: one System One request. Answers come back
/// keyed by the caller-chosen names.
pub struct EvaluateRequest {
    pub state: Value,
    pub model: String,
    /// Question name, e.g. "text" or "item-3". Names route answers back to
    /// the caller; they are not part of the model's prompt.
    pub questions: Vec<(String, Question)>,
}

impl EvaluateRequest {
    /// Builds the request envelope: named questions keep their insertion
    /// order (the API matches answers by name, not position).
    fn to_json(&self) -> serde_json::Value {
        let questions: Map<String, Value> = self
            .questions
            .iter()
            .map(|(name, question)| {
                (
                    name.clone(),
                    serde_json::to_value(question).expect("question serializes"),
                )
            })
            .collect();
        serde_json::json!({
            "model": self.model,
            "state": self.state,
            "questions": questions,
        })
    }
}

impl serde::Serialize for EvaluateRequest {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

/// An answer: exactly one value field is set, selected by its question's
/// kind. Re-serialized verbatim for `jev_ask`'s raw_answer output.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Answer {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noul: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probabilities: Option<BTreeMap<String, f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend: Option<BTreeMap<String, String>>,
}

pub struct EvaluateResponse {
    /// Model that actually answered (may differ from the requested alias).
    pub model: String,
    /// Answers keyed by the question names from the request.
    pub answers: BTreeMap<String, Answer>,
}

/// Transport handle: one per gateway, reusable (reqwest pools internally).
#[derive(Clone)]
pub struct SystemOneClient {
    http: reqwest::Client,
    base_url: String,
}

impl SystemOneClient {
    pub fn new(base_url: &str) -> Self {
        let base_url = base_url.trim_end_matches('/').to_owned();
        Self {
            http: reqwest::Client::builder().build().expect("reqwest clients"),
            base_url,
        }
    }

    fn endpoint(&self) -> String {
        format!("{}{ENDPOINT}", self.base_url)
    }

    /// Sends one evaluation, applying the retry policy. Terminal errors are
    /// always displayable.
    pub async fn evaluate(
        &self,
        api_key: &str,
        request: EvaluateRequest,
    ) -> Result<EvaluateResponse, JevError> {
        let payload = serde_json::to_value(&request).expect("request serializes");
        let mut attempts = 0;
        loop {
            let result = match tokio::time::timeout(TIMEOUT, self.send(api_key, &payload)).await {
                Ok(sent) => sent,
                Err(_) => Err(JevError::timeout()),
            };
            match result {
                Ok(body) => return self.decode(body).await,
                Err(error) => {
                    if !error.retryable() || attempts >= MAX_RETRIES {
                        return Err(error);
                    }
                    attempts += 1;
                    tracing::warn!(
                        status = error.status,
                        attempt = attempts,
                        "jev provider call retryable failure"
                    );
                    tokio::time::sleep(backoff(&error, attempts)).await;
                }
            }
        }
    }

    async fn send(&self, api_key: &str, payload: &Value) -> Result<Vec<u8>, JevError> {
        let response = self
            .http
            .post(self.endpoint())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "application/json")
            .bearer_auth(api_key)
            .json(payload)
            .send()
            .await
            .map_err(|e| JevError {
                status: None,
                retry_after: None,
                message: format!("could not reach the provider: {e}"),
            })?;

        let status = response.status().as_u16();
        let retry_after = retry_after_seconds(response.headers());
        let body = match response.bytes().await {
            // A hostile or broken provider cannot balloon memory.
            Ok(bytes) if bytes.len() <= MAX_RESPONSE_BYTES => bytes,
            Ok(_) => {
                return Err(JevError {
                    status: Some(status),
                    retry_after,
                    message: format!("provider response too large ({status})"),
                });
            }
            Err(e) => {
                return Err(JevError {
                    status: Some(status),
                    retry_after,
                    message: format!("lost the provider response: {e}"),
                });
            }
        };

        if status == 200 {
            Ok(body.to_vec())
        } else {
            Err(JevError::from_status(status, retry_after, &body))
        }
    }

    async fn decode(&self, body: Vec<u8>) -> Result<EvaluateResponse, JevError> {
        let parsed: Value = serde_json::from_slice(&body)
            .map_err(|e| malformed(format!("provider response is not JSON: {e}")))?;

        let answers = parsed.get("answers").cloned().unwrap_or(Value::Null);
        let answers: BTreeMap<String, Answer> = match answers {
            Value::Object(answers) => {
                let mut out = BTreeMap::new();
                for (name, answer) in answers {
                    let answer: Answer = serde_json::from_value(answer).map_err(|e| {
                        malformed(format!(
                            "provider answered with an unknown shape for \"{name}\": {e}"
                        ))
                    })?;
                    out.insert(name, answer);
                }
                out
            }
            _ => return Err(malformed("provider response has no answers")),
        };

        let model = parsed
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        Ok(EvaluateResponse { model, answers })
    }

    /// Authenticated credential check (`GET {base}/v1/models`) for the Test
    /// flow: verifies the key without spending answer tokens.
    pub async fn probe(&self, api_key: &str) -> Result<(), String> {
        let outcome = tokio::time::timeout(
            TIMEOUT,
            self.http
                .get(format!("{}{MODELS_ENDPOINT}", self.base_url))
                .bearer_auth(api_key)
                .send(),
        )
        .await;
        let response = match outcome {
            Ok(Ok(response)) => response,
            Ok(Err(e)) => return Err(format!("could not reach the provider: {e}")),
            Err(_) => return Err("the provider did not respond in time".into()),
        };
        let status = response.status().as_u16();
        match status {
            200 => Ok(()),
            401 | 403 => Err(format!("the TypeSafe API key was rejected ({status})")),
            other => Err(format!(
                "provider error ({other}); the API key was not verified"
            )),
        }
    }
}

/// Delay-seconds form of a `Retry-After` header (RFC 9110 §10.2.3), capped.
fn retry_after_seconds(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(|secs| secs.min(MAX_RETRY_AFTER_SECS))
}

/// Provider-sent `Retry-After`, else full-jitter exponential backoff:
/// base × 2^attempt, capped.
fn backoff(error: &JevError, attempt: u32) -> Duration {
    if let Some(seconds) = error.retry_after {
        return Duration::from_secs(seconds);
    }
    let ceiling = RETRY_BASE_DELAY * (1 << attempt.min(4));
    let jittered = Duration::from_secs_f64(rand::random::<f64>() * ceiling.as_secs_f64());
    jittered.min(RETRY_MAX_DELAY)
}

/// Reads the single answer a one-question tool expects ("text",
/// "condition", "question") or reports a refusal.
pub fn single_answer<'a>(response: &'a EvaluateResponse, name: &str) -> Result<&'a Answer, String> {
    response
        .answers
        .get(name)
        .ok_or_else(|| format!("the model did not answer the question \"{name}\" (refused)"))
}
