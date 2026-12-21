//! What MCP and the REST subset need from the server: the crate's seam
//! (`authenticate` with [`Accept::UserOrAgent`], `spaces_of`, `read_space`,
//! `write_space`, `now`), behind a trait so both surfaces can be tested
//! against an in-memory space before the store exists.

use std::future::Future;

use axum::http::HeaderMap;
use iwilldo_domain::ops::Ctx;
use iwilldo_domain::{DomainResult, LocalDate, SpaceData, SpaceId, Write};

use crate::{Accept, ApiFailure, AppState, Caller};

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
    ) -> impl Future<Output = Result<Vec<SpaceId>, ApiFailure>> + Send;

    fn read_space(
        &self,
        caller: &Caller,
        space: SpaceId,
    ) -> impl Future<Output = Result<SpaceData, ApiFailure>> + Send;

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
    ) -> impl Future<Output = Result<Vec<SpaceId>, ApiFailure>> + Send {
        crate::spaces_of(self, caller)
    }

    fn read_space(
        &self,
        caller: &Caller,
        space: SpaceId,
    ) -> impl Future<Output = Result<SpaceData, ApiFailure>> + Send {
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

/// An in-memory backend for tests: one caller per bearer, spaces held as
/// `SpaceData`, writes applied directly (no HLC, no log).
#[cfg(test)]
pub mod memory {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use iwilldo_domain::{
        AgentId, AgentProfile, Creator, Id, IdSource, Member, MemberProfile, Role, UserId,
    };

    use super::*;

    pub struct Ids(pub u64);

    impl IdSource for Ids {
        fn next_id(&mut self) -> Id {
            self.0 += 1;
            let mut bytes = [0u8; 10];
            bytes[2..].copy_from_slice(&self.0.to_be_bytes());
            Id::v7(1_797_724_800_000 + self.0, bytes)
        }
    }

    pub struct Memory {
        pub tokens: BTreeMap<String, Caller>,
        pub spaces: Mutex<BTreeMap<SpaceId, SpaceData>>,
        pub ids: Mutex<Ids>,
        pub now: Mutex<(i64, LocalDate)>,
    }

    impl Memory {
        /// Users `owner` and `partner` (with agents `Claude` and `Codex`),
        /// one space `Home` holding both and an inbox; tokens `owner` and
        /// `partner`.
        pub fn new(today: LocalDate) -> Memory {
            let mut ids = Ids(1000);
            let owner: UserId = ids.next_id();
            let partner: UserId = ids.next_id();
            let claude: AgentId = ids.next_id();
            let codex: AgentId = ids.next_id();
            let space: SpaceId = ids.next_id();
            let now_ms = today.utc_midnight_ms() + 9 * 3_600_000;
            let mut data = SpaceData::new(space);
            data.name = "Home".into();
            data.apply(&iwilldo_domain::ops::ensure_inbox(&data, now_ms));
            data.members = vec![
                Member {
                    user: owner,
                    role: Role::Owner,
                },
                Member {
                    user: partner,
                    role: Role::Member,
                },
            ];
            data.profiles = vec![
                MemberProfile {
                    user: owner,
                    name: "Olive".into(),
                    email: "owner@example.test".into(),
                    color: None,
                },
                MemberProfile {
                    user: partner,
                    name: "Pat".into(),
                    email: "partner@example.test".into(),
                    color: None,
                },
            ];
            data.agents = vec![
                AgentProfile {
                    agent: claude,
                    user: owner,
                    name: "Claude".into(),
                },
                AgentProfile {
                    agent: codex,
                    user: partner,
                    name: "Codex".into(),
                },
            ];
            let tokens = BTreeMap::from([
                (
                    "owner".to_owned(),
                    Caller::Agent {
                        agent: claude,
                        user: owner,
                    },
                ),
                (
                    "partner".to_owned(),
                    Caller::Agent {
                        agent: codex,
                        user: partner,
                    },
                ),
            ]);
            Memory {
                tokens,
                spaces: Mutex::new(BTreeMap::from([(space, data)])),
                ids: Mutex::new(ids),
                now: Mutex::new((now_ms, today)),
            }
        }

        pub fn space_id(&self) -> SpaceId {
            *self.spaces.lock().unwrap().keys().next().unwrap()
        }

        pub fn caller(&self, token: &str) -> Caller {
            self.tokens[token].clone()
        }

        /// Adds a second space for `token`'s user.
        pub fn add_space(&self, token: &str, name: &str) -> SpaceId {
            let user = self.caller(token).user();
            let id = self.ids.lock().unwrap().next_id();
            let mut data = SpaceData::new(id);
            data.name = name.into();
            data.apply(&iwilldo_domain::ops::ensure_inbox(&data, self.now().0));
            data.members = vec![Member {
                user,
                role: Role::Owner,
            }];
            self.spaces.lock().unwrap().insert(id, data);
            id
        }

        fn member(&self, caller: &Caller, space: SpaceId) -> Result<SpaceData, ApiFailure> {
            let spaces = self.spaces.lock().unwrap();
            let data = spaces.get(&space).ok_or(ApiFailure {
                status: 404,
                code: "NOT_FOUND".into(),
                message: "Space not found".into(),
            })?;
            if data.members.iter().any(|m| m.user == caller.user()) {
                Ok(data.clone())
            } else {
                Err(ApiFailure {
                    status: 403,
                    code: "FORBIDDEN".into(),
                    message: "You do not have access to this space".into(),
                })
            }
        }
    }

    impl Backend for Memory {
        async fn authenticate(&self, headers: &HeaderMap) -> Result<Caller, ApiFailure> {
            headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .and_then(|token| self.tokens.get(token).cloned())
                .ok_or(ApiFailure {
                    status: 401,
                    code: "UNAUTHORIZED".into(),
                    message: "A valid bearer token is required".into(),
                })
        }

        async fn spaces_of(&self, caller: &Caller) -> Result<Vec<SpaceId>, ApiFailure> {
            Ok(self
                .spaces
                .lock()
                .unwrap()
                .values()
                .filter(|s| s.members.iter().any(|m| m.user == caller.user()))
                .map(|s| s.id)
                .collect())
        }

        async fn read_space(
            &self,
            caller: &Caller,
            space: SpaceId,
        ) -> Result<SpaceData, ApiFailure> {
            self.member(caller, space)
        }

        async fn write_space<T: Send + 'static>(
            &self,
            caller: &Caller,
            space: SpaceId,
            op: impl SpaceOp<T>,
        ) -> Result<T, ApiFailure> {
            let data = self.member(caller, space)?;
            let (agent, user) = match caller {
                Caller::Agent { agent, user } => (Some(*agent), *user),
                Caller::User { user } => (None, *user),
            };
            let mut ids = self.ids.lock().unwrap();
            let mut ctx = Ctx {
                now_ms: self.now().0,
                today: self.now().1,
                actor: Creator {
                    user: Some(user),
                    agent,
                },
                ids: &mut *ids,
            };
            match op(&data, &mut ctx) {
                Ok((out, writes)) => {
                    let mut spaces = self.spaces.lock().unwrap();
                    spaces.get_mut(&space).unwrap().apply(&writes);
                    Ok(out)
                }
                Err(e) => Err(ApiFailure {
                    status: 400,
                    code: "BAD_REQUEST".into(),
                    message: e.message,
                }),
            }
        }

        fn now(&self) -> (i64, LocalDate) {
            *self.now.lock().unwrap()
        }
    }

    impl Memory {
        /// Moves the clock `ms` forward (the day stays).
        pub fn tick(&self, ms: i64) {
            self.now.lock().unwrap().0 += ms;
        }
    }
}
