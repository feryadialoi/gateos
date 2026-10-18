//! Best-effort client IP extractor for rate limiting. Falls back to
//! "local" when the request did not come through the connect-info service
//! (e.g. direct in-process tests).

use std::net::{IpAddr, SocketAddr};

use axum::extract::FromRequestParts;

#[derive(Debug, Clone)]
pub struct PeerIp(pub IpAddr);

impl<S: Send + Sync> FromRequestParts<S> for PeerIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        if let Some(info) = parts
            .extensions
            .get::<axum::extract::ConnectInfo<SocketAddr>>()
        {
            Ok(Self(info.0.ip()))
        } else {
            Ok(Self(IpAddr::from([127, 0, 0, 1])))
        }
    }
}
