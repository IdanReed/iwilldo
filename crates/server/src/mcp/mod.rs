//! `/api/mcp` (M2 B3; contract `docs/mcp.md`): stateless Streamable HTTP
//! with JSON responses, answering like the fork for its 16 kept tools —
//! the same names, schemas, validation texts and text outlines, minus notes,
//! comments, times and durations, plus `placement` on `schedule_tasks` and
//! `move_tasks`.
//!
//! - [`transport`]: the hand-rolled JSON-RPC transport (rmcp's can't match
//!   the fork's wire behaviour, `docs/mcp.md` §Transport);
//! - [`args`] + [`zod`]: input schemas and zod-compatible validation;
//! - [`tools`]: the tools on the crate's seam ([`backend::Backend`]);
//! - [`render`]: the text outlines.
//!
//! The router's paths are relative to its mount point: `router()` mounts it
//! with `.nest("/api/mcp", …)`, so `/` here is `/api/mcp`.

pub mod args;
pub mod backend;
pub mod memory;
pub mod render;
pub mod text;
pub mod tools;
pub mod transport;
pub mod zod;

#[cfg(test)]
mod tests;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;

use crate::SharedState;
use backend::Backend;
use transport::HttpAnswer;

impl IntoResponse for HttpAnswer {
    fn into_response(self) -> Response {
        let mut response = (
            StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            self.body,
        )
            .into_response();
        let headers = response.headers_mut();
        headers.remove("content-type");
        for (name, value) in self.headers {
            if let Ok(value) = HeaderValue::from_str(&value) {
                headers.insert(HeaderName::from_static(name), value);
            }
        }
        response
    }
}

async fn endpoint<B: Backend>(
    State(backend): State<std::sync::Arc<B>>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method != Method::POST && method != Method::GET && method != Method::DELETE {
        // The fork's catch-all for unregistered `/api/*` routes.
        return (
            StatusCode::NOT_FOUND,
            [("content-type", "application/json; charset=utf-8")],
            r#"{"error":"Not found"}"#,
        )
            .into_response();
    }
    transport::handle(backend.as_ref(), &method, &headers, &body)
        .await
        .into_response()
}

/// The MCP endpoint over any backend (tests use an in-memory one).
pub fn router_with<B: Backend>(backend: std::sync::Arc<B>) -> Router {
    Router::new()
        .route("/", any(endpoint::<B>))
        .with_state(backend)
}

pub fn router(state: SharedState) -> Router {
    router_with(state)
}
