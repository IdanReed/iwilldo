//! `/api/mcp` (M2 B3): stateless Streamable HTTP with JSON responses, the
//! fork's 16 kept tools with their names, parameters and text outlines
//! (`docs/mcp.md`, from `docs/fork/mcp.md`), built on the crate's seam
//! (`authenticate` with `Accept::UserOrAgent`, `read_space`, `write_space`).

use axum::Router;

use crate::SharedState;

pub fn router(state: SharedState) -> Router {
    let _ = state;
    todo!("M2 B3")
}
