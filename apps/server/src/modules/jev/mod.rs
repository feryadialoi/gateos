//! Builtin servers: tools implemented by the gateway itself, exposed through
//! per-user connections instead of external MCP upstreams. A builtin
//! connection stores `server_url = builtin://jev` with the TypeSafe API key
//! as its bearer credential — the same owner-scoped row, enable/disable, and
//! per-user credential vault as streamable-HTTP connections, minus the
//! outbound MCP session.

pub mod client;
pub mod tools;

use serde_json::{Map, Value};

use crate::config::Config;

/// The only builtin server name supported in this build; it names both the
/// `builtin://jev` endpoint label and the persisted transport value.
pub const BUILTIN_SERVER_NAME: &str = "jev";
pub const TRANSPORT_BUILTIN: &str = "builtin";

/// True when a connection's server_url points at a builtin server.
pub fn is_builtin_url(server_url: &str) -> bool {
    server_url.starts_with("builtin://")
}

/// The transport_type a given server_url implies. Builtin URLs are stored
/// with transport 'builtin' so the rest of the service branches on the
/// persisted column instead of re-parsing URLs.
pub fn transport_type_for(server_url: &str) -> &'static str {
    if is_builtin_url(server_url) {
        TRANSPORT_BUILTIN
    } else {
        "streamable_http"
    }
}

/// Validates a `builtin://<name>` URL and returns its normalized form.
pub fn validate_builtin_url(raw: &str) -> Result<url::Url, String> {
    let name = raw
        .strip_prefix("builtin://")
        .ok_or_else(|| "builtin URLs must look like builtin://<name>".to_string())?;
    if name != BUILTIN_SERVER_NAME {
        return Err(format!(
            "unknown builtin server: builtin://{name} (supported: builtin://{BUILTIN_SERVER_NAME})"
        ));
    }
    // Opaque host; the URL is a stable label, never resolved or dialed.
    Ok(url::Url::parse(&format!("builtin://{BUILTIN_SERVER_NAME}")).expect("static builtin url"))
}

/// Result of one builtin tool execution.
#[derive(Debug)]
pub enum BuiltinOutcome {
    /// Tool output that goes back to the caller as MCP content.
    Ok(Value),
    /// In-band tool failure (MCP isError semantics), message only.
    Failed(String),
}

/// Executes toolbox calls. Stateless and cheap to construct.
pub struct JevProvider {
    client: client::SystemOneClient,
    model: String,
}

impl JevProvider {
    pub fn new(base_url: &str, model: &str) -> Self {
        Self {
            client: client::SystemOneClient::new(base_url),
            model: model.to_owned(),
        }
    }

    pub fn from_config(config: &Config) -> Self {
        Self::new(&config.typesafe_base_url, &config.typesafe_model)
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub async fn call(
        &self,
        api_key: &str,
        tool_name: &str,
        arguments: Option<&Map<String, Value>>,
    ) -> BuiltinOutcome {
        let args = arguments.cloned().unwrap_or_default();
        let result = match tool_name {
            "jev_classify" => tools::classify(&self.client, api_key, &self.model, args).await,
            "jev_check" => tools::check(&self.client, api_key, &self.model, args).await,
            "jev_score" => tools::score(&self.client, api_key, &self.model, args).await,
            "jev_rank" => tools::rank(&self.client, api_key, &self.model, args).await,
            "jev_ask" => tools::ask(&self.client, api_key, &self.model, args).await,
            "jev_health" => Ok(tools::health(api_key, &self.model)),
            other => {
                return BuiltinOutcome::Failed(format!("unknown builtin tool: {other}"));
            }
        };
        match result {
            Ok(output) => BuiltinOutcome::Ok(output),
            Err(message) => BuiltinOutcome::Failed(message),
        }
    }

    /// Credential check for the connection Test/Validate flow: a cheap
    /// authenticated GET that never consumes tokens, unlike a live
    /// classification call.
    pub async fn probe(&self, api_key: &str) -> Result<(), String> {
        self.client.probe(api_key).await
    }
}

#[cfg(test)]
mod builtin_url_tests {
    use super::*;

    #[test]
    fn jev_is_the_accepted_builtin() {
        let url = validate_builtin_url("builtin://jev").expect("jev accepted");
        assert_eq!(url.scheme(), "builtin");
        assert_eq!(url.as_str(), "builtin://jev");
        assert!(is_builtin_url(url.as_str()));
        assert_eq!(transport_type_for("builtin://jev"), "builtin");
        assert_eq!(
            transport_type_for("https://mcp.example.com"),
            "streamable_http"
        );
    }

    #[test]
    fn other_builtin_names_and_shapes_are_rejected() {
        assert!(validate_builtin_url("builtin://other").is_err());
        assert!(validate_builtin_url("builtin://jev/extra").is_err());
        assert!(validate_builtin_url("https://example.com").is_err());
    }
}
