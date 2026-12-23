//! An in-memory [`Backend`]: users, agents and spaces held as `SpaceData`,
//! writes applied directly (no HLC, no log, no store). The MCP/REST unit
//! tests use it, and so does `wbd-diff` to diff the surfaces against the
//! fork without the store; the T1 replay runs on the real server.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::HeaderMap;
use iwilldo_domain::ops::Ctx;
use iwilldo_domain::{
    AgentId, AgentProfile, Creator, Id, IdSource, LocalDate, Member, MemberProfile, Role,
    SpaceData, SpaceId, UserId,
};

use super::backend::{Backend, SpaceOp};
use crate::{ApiFailure, Caller, SpaceRead};

/// Counter-based uuidv7s (unique per backend, ordered by creation).
pub struct Ids(pub u64);

impl IdSource for Ids {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        let mut bytes = [0u8; 10];
        bytes[2..].copy_from_slice(&self.0.to_be_bytes());
        Id::v7(1_797_724_800_000 + self.0, bytes)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Clock {
    /// (Unix ms, today); tests move it with [`Memory::tick`].
    Fixed(i64, LocalDate),
    /// The system clock, today in UTC; strictly increasing per call (the
    /// last value), so two requests never share a creation time.
    System(i64),
}

struct User {
    email: String,
    name: String,
    agent: Option<(AgentId, String)>,
}

pub struct Memory {
    tokens: Mutex<BTreeMap<String, Caller>>,
    users: Mutex<BTreeMap<UserId, User>>,
    pub spaces: Mutex<BTreeMap<SpaceId, SpaceData>>,
    ids: Mutex<Ids>,
    clock: Mutex<Clock>,
}

impl Memory {
    pub fn empty(clock: Clock) -> Memory {
        Memory {
            tokens: Mutex::default(),
            users: Mutex::default(),
            spaces: Mutex::default(),
            ids: Mutex::new(Ids(1000)),
            clock: Mutex::new(clock),
        }
    }

    /// The tests' world: users `owner` and `partner` (agents `Claude` and
    /// `Codex`, emails `<token>@example.test`) sharing a space `Home`.
    pub fn new(today: LocalDate) -> Memory {
        let m = Memory::empty(Clock::Fixed(today.utc_midnight_ms() + 9 * 3_600_000, today));
        m.add_user("owner", "owner@example.test", "Olive", Some("Claude"));
        m.add_user("partner", "partner@example.test", "Pat", Some("Codex"));
        m.add_space("owner", "Home", &["partner"]);
        m
    }

    /// A user whose bearer is `token`: its agent's token when it has one
    /// (as MCP clients call), else the user's own.
    pub fn add_user(&self, token: &str, email: &str, name: &str, agent: Option<&str>) -> Caller {
        let mut ids = self.ids.lock().unwrap();
        let user = ids.next_id();
        let agent = agent.map(|name| (ids.next_id(), name.to_owned()));
        let caller = match &agent {
            Some((agent, _)) => Caller::Agent {
                agent: *agent,
                user,
            },
            None => Caller::User { user },
        };
        self.users.lock().unwrap().insert(
            user,
            User {
                email: email.to_owned(),
                name: name.to_owned(),
                agent,
            },
        );
        self.tokens
            .lock()
            .unwrap()
            .insert(token.to_owned(), caller.clone());
        caller
    }

    /// A space owned by `owner`'s user with the others as members, and its
    /// inbox.
    pub fn add_space(&self, owner: &str, name: &str, members: &[&str]) -> SpaceId {
        let id = self.ids.lock().unwrap().next_id();
        let mut data = SpaceData::new(id);
        data.name = name.to_owned();
        data.apply(&iwilldo_domain::ops::ensure_inbox(&data, self.now().0));
        let users = self.users.lock().unwrap();
        let everyone =
            std::iter::once((owner, Role::Owner)).chain(members.iter().map(|m| (*m, Role::Member)));
        for (token, role) in everyone {
            let user = self.caller(token).user();
            let record = &users[&user];
            data.members.push(Member { user, role });
            data.profiles.push(MemberProfile {
                user,
                name: record.name.clone(),
                email: record.email.clone(),
                color: None,
            });
            if let Some((agent, name)) = &record.agent {
                data.agents.push(AgentProfile {
                    agent: *agent,
                    user,
                    name: name.clone(),
                });
            }
        }
        drop(users);
        self.spaces.lock().unwrap().insert(id, data);
        id
    }

    /// The first space.
    pub fn space_id(&self) -> SpaceId {
        *self.spaces.lock().unwrap().keys().next().unwrap()
    }

    pub fn caller(&self, token: &str) -> Caller {
        self.tokens.lock().unwrap()[token].clone()
    }

    /// Moves a fixed clock `ms` forward (the day stays).
    pub fn tick(&self, ms: i64) {
        if let Clock::Fixed(now, _) = &mut *self.clock.lock().unwrap() {
            *now += ms;
        }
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
        let token = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        token
            .and_then(|token| self.tokens.lock().unwrap().get(token).cloned())
            .ok_or(ApiFailure {
                status: 401,
                code: "UNAUTHORIZED".into(),
                message: "A valid bearer token is required".into(),
            })
    }

    async fn spaces_of(
        &self,
        caller: &Caller,
    ) -> Result<Vec<iwilldo_domain::SpaceInfo>, ApiFailure> {
        Ok(self
            .spaces
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.members.iter().any(|m| m.user == caller.user()))
            .map(|s| iwilldo_domain::SpaceInfo {
                id: s.id,
                name: s.name.clone(),
                members: s.members.clone(),
            })
            .collect())
    }

    async fn read_space(&self, caller: &Caller, space: SpaceId) -> Result<SpaceRead, ApiFailure> {
        self.member(caller, space).map(SpaceRead::from)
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
        let (now_ms, today) = self.now();
        let mut ids = self.ids.lock().unwrap();
        let mut ctx = Ctx {
            now_ms,
            today,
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
        let mut clock = self.clock.lock().unwrap();
        match *clock {
            Clock::Fixed(ms, today) => (ms, today),
            Clock::System(last) => {
                let ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as i64)
                    .max(last + 1);
                *clock = Clock::System(ms);
                let today = LocalDate::from_utc_ms(ms).unwrap_or(LocalDate::MIN);
                (ms, today)
            }
        }
    }
}
