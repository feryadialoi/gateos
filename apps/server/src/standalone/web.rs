//! The web UI: the static export of `apps/web` inside the binary.

use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};

use crate::platform::ApiError;

/// Made by `GATEOS_WEB_EXPORT=1 npm run build`. `build.rs` stops a release build
/// without it; a debug build reads the folder while it runs.
#[derive(rust_embed::Embed)]
#[folder = "../web/out"]
#[allow_missing = true]
struct Files;

/// Every path that is not the API, `/auth` or `/mcp`.
pub async fn serve(request: Request) -> Response {
    let path = request.uri().path();
    if path.starts_with("/api/") || path.starts_with("/auth/") {
        return ApiError::not_found().into_response();
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if path == "/" {
        return Redirect::temporary("/dashboard").into_response();
    }
    if let Some(response) = find(path) {
        return response;
    }
    match Files::get("404.html") {
        Some(page) => (StatusCode::NOT_FOUND, Html(page.data)).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            "The web UI is not part of this build. Build it with `make standalone`.",
        )
            .into_response(),
    }
}

fn find(path: &str) -> Option<Response> {
    let path = exported_path(path.trim_start_matches('/'));
    let file = Files::get(&path).or_else(|| Files::get(&format!("{path}.html")))?;
    // The names of these files change with their content.
    let cache = if path.starts_with("_next/static/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    Some(
        (
            [
                (header::CONTENT_TYPE, file.metadata.mimetype().to_string()),
                (header::CACHE_CONTROL, cache.to_string()),
            ],
            file.data,
        )
            .into_response(),
    )
}

/// The export has one page for all connections, `connections/_`, because their ids
/// are not known when it is built. `connections/<id>`, `connections/<id>.txt` and
/// `connections/<id>/...` are all served from it.
fn exported_path(path: &str) -> String {
    let Some(rest) = path.strip_prefix("connections/") else {
        return path.to_string();
    };
    let end = rest.find(['.', '/']).unwrap_or(rest.len());
    let (id, tail) = rest.split_at(end);
    match uuid::Uuid::parse_str(id) {
        Ok(_) => format!("connections/_{tail}"),
        Err(_) => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::exported_path;

    #[test]
    fn every_connection_uses_the_one_exported_page() {
        let id = "11111111-2222-4333-8844-555555555555";
        for (path, file) in [
            (format!("connections/{id}"), "connections/_"),
            (format!("connections/{id}.txt"), "connections/_.txt"),
            (
                format!("connections/{id}/__next._tree.txt"),
                "connections/_/__next._tree.txt",
            ),
            ("connections/new".into(), "connections/new"),
            ("connections".into(), "connections"),
            (format!("other/{id}"), &format!("other/{id}")),
        ] {
            assert_eq!(exported_path(&path), file);
        }
    }
}
