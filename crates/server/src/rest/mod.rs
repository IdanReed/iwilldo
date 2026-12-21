//! The REST subset `ido-api` uses (M2 B3; `docs/fork/rest.md`): spaces,
//! task move and schedule, day and section item lists, with the fork's
//! paths, bodies, status codes and error format. Mounted under `/api/v1`.

use axum::Router;

use crate::SharedState;

pub fn router(state: SharedState) -> Router {
    let _ = state;
    todo!("M2 B3")
}
