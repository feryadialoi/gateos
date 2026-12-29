//! Refuses requests that a website could make to this server through the user's
//! browser (SECURITY-SENSITIVE: without a sign-in, this is the protection).

use axum::extract::Request;
use axum::http::uri::Authority;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

pub async fn check(port: u16, request: Request, next: Next) -> Response {
    if allowed(request.headers(), port) {
        return next.run(request).await;
    }
    let error = serde_json::json!({ "error": {
        "code": "forbidden",
        "message": "this GateOS only answers programs and pages on this computer",
    }});
    (StatusCode::FORBIDDEN, axum::Json(error)).into_response()
}

/// - `Host` must name this computer. With DNS rebinding a website points its own
///   name at 127.0.0.1, and the browser then sends that name.
/// - Browsers send `Origin` with every request that can change something. It must
///   be this server's own page. Programs send none.
fn allowed(headers: &HeaderMap, port: u16) -> bool {
    let host_ok = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<Authority>().ok())
        .is_some_and(|host| is_loopback(host.host()));
    let origin_ok = headers.get(header::ORIGIN).is_none_or(|origin| {
        origin
            .to_str()
            .ok()
            .and_then(|v| v.strip_prefix("http://"))
            .and_then(|v| v.parse::<Authority>().ok())
            .is_some_and(|origin| {
                is_loopback(origin.host()) && origin.port_u16().unwrap_or(80) == port
            })
    });
    host_ok && origin_ok
}

fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(host: Option<&str>, origin: Option<&str>) -> bool {
        let mut headers = HeaderMap::new();
        for (name, value) in [(header::HOST, host), (header::ORIGIN, origin)] {
            if let Some(value) = value {
                headers.insert(name, value.parse().unwrap());
            }
        }
        allowed(&headers, 8180)
    }

    #[test]
    fn this_computer_is_allowed() {
        for host in [
            "127.0.0.1:8180",
            "localhost:8180",
            "LOCALHOST",
            "[::1]:8180",
        ] {
            assert!(check(Some(host), None), "{host}");
        }
        for origin in ["http://127.0.0.1:8180", "http://localhost:8180"] {
            assert!(check(Some("127.0.0.1:8180"), Some(origin)), "{origin}");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for host in [
            None,
            Some("evil.example"),
            Some("evil.example:8180"),
            Some("127.0.0.1.evil.example"),
            Some("localhost.evil.example:8180"),
            Some("192.168.1.10:8180"),
            Some("0.0.0.0:8180"),
        ] {
            assert!(!check(host, None), "{host:?}");
        }
        for origin in [
            "null",
            "",
            "https://evil.example",
            "http://evil.example:8180",
            "http://127.0.0.1.evil.example:8180",
            // Another program's page on this computer.
            "http://127.0.0.1:3000",
            "http://localhost",
            "https://127.0.0.1:8180",
        ] {
            assert!(!check(Some("127.0.0.1:8180"), Some(origin)), "{origin}");
        }
    }
}
