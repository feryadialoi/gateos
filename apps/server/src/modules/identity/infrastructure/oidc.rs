//! Google OIDC infrastructure: discovery, authorization URL construction, code
//! exchange and ID-token validation. Delegates all token cryptography to the
//! `openidconnect` crate (issuer, audience, expiration, nonce, signature, PKCE).

use std::sync::Arc;

use openidconnect::core::{
    CoreAuthenticationFlow, CoreClient, CoreIdTokenClaims, CoreIdTokenVerifier, CoreProviderMetadata,
};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, IssuerUrl, Nonce, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
};
use tokio::sync::OnceCell;

use crate::modules::identity::domain::{IdentityError, ValidatedIdentity};

/// Configuration for lazily-initialized OIDC discovery (first sign-in triggers
/// discovery; boot never requires the provider to be reachable).
#[derive(Clone)]
pub struct OidcSettings {
    pub issuer: String,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub redirect_url: String,
}

/// Holds discovered provider metadata and builds typed clients on demand
/// (the openidconnect `Client` uses typestate parameters, so we keep the
/// concrete metadata rather than a typestate'd client).
pub struct OidcProvider {
    provider_metadata: CoreProviderMetadata,
    client_id: ClientId,
    client_secret: Option<ClientSecret>,
    redirect_url: RedirectUrl,
    scopes: Vec<Scope>,
}

/// Latest-discovery holder used by the identity service.
pub struct LazyOidc {
    settings: OidcSettings,
    cell: OnceCell<Arc<OidcProvider>>,
}

impl LazyOidc {
    pub fn new(settings: OidcSettings) -> Self {
        Self { settings, cell: OnceCell::new() }
    }

    pub async fn get(&self) -> Result<Arc<OidcProvider>, IdentityError> {
        self.cell
            .get_or_try_init(|| async {
                let client_id = self
                    .settings
                    .client_id
                    .clone()
                    .ok_or_else(|| IdentityError::AuthFailed("google client not configured".into()))?;
                let client_secret = self
                    .settings
                    .client_secret
                    .clone()
                    .ok_or_else(|| {
                        IdentityError::AuthFailed("google client secret not configured".into())
                    })?;
                OidcProvider::discover(
                    &self.settings.issuer,
                    &client_id,
                    &client_secret,
                    &self.settings.redirect_url,
                )
                .await
                .map(Arc::new)
            })
            .await
            .map(Arc::clone)
    }
}

/// Values needed to persist flow state before the browser leaves for Google.
pub struct StartedFlow {
    pub csrf_secret: String,
    pub nonce_secret: String,
    pub pkce_verifier: String,
    pub authorization_url: openidconnect::url::Url,
}

impl OidcProvider {
    /// Builds the provider by fetching metadata via discovery.
    pub async fn discover(
        issuer: &str,
        client_id: &str,
        client_secret: &str,
        redirect_url: &str,
    ) -> Result<Self, IdentityError> {
        let http = oidc_http_client();

        let issuer_url = IssuerUrl::new(issuer.to_string())
            .map_err(|e| IdentityError::AuthFailed(format!("invalid issuer: {e}")))?;

        let provider_metadata = CoreProviderMetadata::discover_async(issuer_url, &http)
            .await
            .map_err(|e| IdentityError::AuthFailed(format!("discovery failed: {e}")))?;

        Ok(Self {
            provider_metadata,
            client_id: ClientId::new(client_id.to_string()),
            client_secret: Some(ClientSecret::new(client_secret.to_string())),
            redirect_url: RedirectUrl::new(redirect_url.to_string())
                .map_err(|e| IdentityError::AuthFailed(format!("invalid redirect url: {e}")))?,
            scopes: vec![
                Scope::new("openid".into()),
                Scope::new("email".into()),
                Scope::new("profile".into()),
            ],
        })
    }

    /// Builds a ready-to-use client for a single flow operation.
    /// (Removed: build inline in start/complete so the client's typestate
    /// parameters stay inferred from the provider metadata.)

    /// Creates a new login flow: returns the pieces that must be persisted
    /// server-side plus the URL to redirect the browser to.
    pub fn start(&self) -> StartedFlow {
        // The client's typestate params are inferred from the provider metadata;
        // build it inline for each operation.
        let client = CoreClient::from_provider_metadata(
            self.provider_metadata.clone(),
            self.client_id.clone(),
            self.client_secret.clone(),
        )
        .set_redirect_uri(self.redirect_url.clone());

        let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, csrf_token, nonce) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scopes(self.scopes.iter().cloned())
            .set_pkce_challenge(pkce_challenge)
            .url();

        StartedFlow {
            csrf_secret: csrf_token.secret().clone(),
            nonce_secret: nonce.secret().clone(),
            pkce_verifier: pkce_verifier.secret().clone(),
            authorization_url: url,
        }
    }

    /// Exchanges the authorization code and validates the ID token (signature,
    /// issuer, audience, expiration, nonce). Returns validated identity claims.
    pub async fn complete(
        &self,
        code: &str,
        pkce_verifier: &str,
        nonce: &str,
    ) -> Result<CompletedFlow, IdentityError> {
        let client = CoreClient::from_provider_metadata(
            self.provider_metadata.clone(),
            self.client_id.clone(),
            self.client_secret.clone(),
        )
        .set_redirect_uri(self.redirect_url.clone());
        let http = oidc_http_client();

        let token = client
            .exchange_code(AuthorizationCode::new(code.to_string()))
            .map_err(|e| IdentityError::AuthFailed(format!("token exchange configuration: {e}")))?
            .set_pkce_verifier(PkceCodeVerifier::new(pkce_verifier.to_string()))
            .request_async(&http)
            .await
            .map_err(|e| IdentityError::AuthFailed(format!("token exchange failed: {e}")))?;

        let id_token = token
            .id_token()
            .ok_or_else(|| IdentityError::AuthFailed("server did not return an ID token".into()))?;

        let verifier: CoreIdTokenVerifier = client.id_token_verifier();
        let claims: &CoreIdTokenClaims = id_token
            .claims(&verifier, &Nonce::new(nonce.to_string()))
            .map_err(|e| IdentityError::AuthFailed(format!("ID token validation failed: {e}")))?;

        // Identity is keyed by the stable subject; email is display data only (ADR-0002).
        let email = claims
            .email()
            .map(|e| e.as_str().to_string())
            .ok_or_else(|| IdentityError::AuthFailed("ID token missing email claim".into()))?;

        let name = claims
            .name()
            .and_then(|localized| localized.get(None))
            .map(|n| n.as_str().to_string());
        let picture = claims
            .picture()
            .and_then(|localized| localized.get(None))
            .map(|p| p.as_str().to_string());

        Ok(CompletedFlow {
            identity: ValidatedIdentity {
                provider: crate::modules::identity::domain::Provider::Google,
                subject: claims.subject().as_str().to_string(),
                email,
                email_verified: claims.email_verified().unwrap_or(false),
                name,
                picture,
            },
        })
    }
}

/// Result of a completed exchange + validation.
pub struct CompletedFlow {
    pub identity: ValidatedIdentity,
}

/// The OIDC library documents that its HTTP client must not follow redirects
/// (SSRF guidance from the crate docs).
fn oidc_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("reqwest client should build")
}
