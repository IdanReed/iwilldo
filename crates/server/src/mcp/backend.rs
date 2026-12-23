//! What MCP and the REST subset need from the server: the crate's seam
//! (`authenticate` with [`Accept::UserOrAgent`], `spaces_of`, `read_space`,
//! `write_space`, `now`), behind a trait so both surfaces can be tested
//! against an in-memory space before the store exists.

use std::future::Future;

use axum::http::HeaderMap;
use iwilldo_domain::ops::Ctx;
use iwilldo_domain::{DomainResult, LocalDate, SpaceData, SpaceId, SpaceInfo, Write};

use crate::{Accept, ApiFailure, AppState, Caller, SpaceRead};

/// A domain operation run by [`Backend::write_space`]: reads the space and
/// returns its result and the writes to apply (all or nothing).
pub trait SpaceOp<T>:
    FnOnce(&SpaceData, &mut Ctx) -> DomainResult<(T, Vec<Write>)> + Send + 'static
{
}

impl<T, F> SpaceOp<T> for F where
    F: FnOnce(&SpaceData, &mut Ctx) -> DomainResult<(T, Vec<Write>)> + Send + 'static
{
}

pub trait Backend: Send + Sync + 'static {
    /// An agent token or a user's OIDC bearer.
    fn authenticate(
        &self,
        headers: &HeaderMap,
    ) -> impl Future<Output = Result<Caller, ApiFailure>> + Send;

    fn spaces_of(
        &self,
        caller: &Caller,
    ) -> impl Future<Output = Result<Vec<SpaceInfo>, ApiFailure>> + Send;

    fn read_space(
        &self,
        caller: &Caller,
        space: SpaceId,
    ) -> impl Future<Output = Result<SpaceRead, ApiFailure>> + Send;

    fn write_space<T: Send + 'static>(
        &self,
        caller: &Caller,
        space: SpaceId,
        op: impl SpaceOp<T>,
    ) -> impl Future<Output = Result<T, ApiFailure>> + Send;

    /// (Unix ms, today in `IWILLDO_TZ`).
    fn now(&self) -> (i64, LocalDate);
}

impl Backend for AppState {
    fn authenticate(
        &self,
        headers: &HeaderMap,
    ) -> impl Future<Output = Result<Caller, ApiFailure>> + Send {
        crate::authenticate(self, headers, Accept::UserOrAgent)
    }

    fn spaces_of(
        &self,
        caller: &Caller,
    ) -> impl Future<Output = Result<Vec<SpaceInfo>, ApiFailure>> + Send {
        crate::spaces_of(self, caller)
    }

    fn read_space(
        &self,
        caller: &Caller,
        space: SpaceId,
    ) -> impl Future<Output = Result<SpaceRead, ApiFailure>> + Send {
        crate::read_space(self, caller, space)
    }

    fn write_space<T: Send + 'static>(
        &self,
        caller: &Caller,
        space: SpaceId,
        op: impl SpaceOp<T>,
    ) -> impl Future<Output = Result<T, ApiFailure>> + Send {
        crate::write_space(self, caller, space, op)
    }

    fn now(&self) -> (i64, LocalDate) {
        crate::now(self)
    }
}
