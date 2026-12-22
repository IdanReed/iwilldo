//! Running a script against a server: the HTTP client, the per-case world
//! on each server (fresh users and spaces, so cases are independent), and
//! the executor.

use std::collections::BTreeMap;
use std::sync::Arc;

use iwilldo_domain::LocalDate;
use iwilldo_server::mcp::memory::{Clock, Memory};
use serde_json::{Value, json};

use crate::script::{
    Outcome, Script, Step, Who, World, date_expr, missing_id, substitute, substitute_str,
};

pub const MCP_ACCEPT: &str = "application/json, text/event-stream";

/// An HTTP server under test (the fork's container, or ours in process).
#[derive(Clone)]
pub struct Server {
    pub base: String,
    client: reqwest::Client,
    /// Runs before each request (our server's clock moves on).
    before: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// A raw answer.
pub struct Answer {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

impl Server {
    pub fn new(base: &str) -> Server {
        assert!(
            base.starts_with("http://127.0.0.1:") || base.starts_with("http://localhost:"),
            "wbd-diff only talks to local servers, not {base}"
        );
        Server {
            base: base.trim_end_matches('/').to_owned(),
            client: reqwest::Client::builder()
                .no_proxy()
                .build()
                .expect("an HTTP client"),
            before: None,
        }
    }

    pub async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Answer {
        if let Some(before) = &self.before {
            before();
        }
        let method = reqwest::Method::from_bytes(method.as_bytes()).expect("a method");
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = body {
            request = request.body(body);
        }
        let response = match request.send().await {
            Ok(response) => response,
            // A dropped connection (a panicking handler) is a difference
            // like any other.
            Err(e) => {
                return Answer {
                    status: 0,
                    headers: BTreeMap::new(),
                    body: format!("no answer: {e}"),
                };
            }
        };
        let status = response.status().as_u16();
        let headers = ["content-type", "allow", "www-authenticate"]
            .iter()
            .filter_map(|name| {
                let value = response.headers().get(*name)?.to_str().ok()?;
                Some(((*name).to_owned(), value.to_owned()))
            })
            .collect();
        let body = response.text().await.unwrap_or_default();
        Answer {
            status,
            headers,
            body,
        }
    }

    async fn json(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: &Value,
    ) -> (u16, Value) {
        let bearer = token.map(|t| format!("Bearer {t}"));
        let mut headers = vec![("content-type", "application/json")];
        if let Some(b) = &bearer {
            headers.push(("authorization", b.as_str()));
        }
        let answer = self
            .send(method, path, &headers, Some(body.to_string().into_bytes()))
            .await;
        (
            answer.status,
            serde_json::from_str(&answer.body).unwrap_or(Value::Null),
        )
    }
}

/// Unique emails per run and case (the fork's accounts live as long as
/// its container).
pub fn emails(nonce: &str, case: u64) -> (String, String) {
    (
        format!("owner-{nonce}-{case}@example.test"),
        format!("partner-{nonce}-{case}@example.test"),
    )
}

fn world(
    space: String,
    space2: Option<String>,
    (owner_email, partner_email): (String, String),
    ids: [(&str, String); 4],
    tokens: [String; 2],
) -> World {
    let mut vars = BTreeMap::from([
        ("space".to_owned(), space),
        ("email.owner".to_owned(), owner_email),
        ("email.partner".to_owned(), partner_email),
    ]);
    if let Some(space2) = space2 {
        vars.insert("space2".to_owned(), space2);
    }
    for (name, id) in ids {
        vars.insert(name.to_owned(), id);
    }
    let [owner, partner] = tokens;
    World {
        vars,
        tokens: BTreeMap::from([(Who::Owner, owner), (Who::Partner, partner)]),
    }
}

/// A fresh world on the fork: two users with agents (`Claude`, `Codex`),
/// the owner's space `Home` shared with the partner (editor), optionally
/// the owner's second space `Studio`; each member reads each space once so
/// its member profile exists, as on IWillDo.
pub async fn provision_fork(fork: &Server, nonce: &str, case: u64, second_space: bool) -> World {
    let emails = emails(nonce, case);
    let trpc = |procedure: &'static str, input: Value, token: Option<String>| async move {
        let (status, doc) = fork
            .json(
                "POST",
                &format!("/api/trpc/{procedure}"),
                token.as_deref(),
                &input,
            )
            .await;
        assert_eq!(status, 200, "tRPC {procedure}: {doc}");
        doc["result"]["data"].clone()
    };
    let mut users = Vec::new();
    for (email, agent) in [(&emails.0, "Claude"), (&emails.1, "Codex")] {
        let reg = trpc(
            "register",
            json!({"email": email, "password": "synthetic-wbd-diff-pw"}),
            None,
        )
        .await;
        let session = reg["token"].as_str().unwrap().to_owned();
        let agent = trpc(
            "createAgent",
            json!({ "name": agent }),
            Some(session.clone()),
        )
        .await;
        users.push((
            reg["userId"].as_str().unwrap().to_owned(),
            session,
            agent["id"].as_str().unwrap().to_owned(),
            agent["token"].as_str().unwrap().to_owned(),
        ));
    }
    let create_space = |name: &'static str, session: String| async move {
        let (status, doc) = fork
            .json(
                "POST",
                "/api/v1/spaces",
                Some(&session),
                &json!({ "name": name }),
            )
            .await;
        assert_eq!(status, 201, "create space: {doc}");
        doc["space"]["id"].as_str().unwrap().to_owned()
    };
    let space = create_space("Home", users[0].1.clone()).await;
    let invite = trpc(
        "sharing.invite",
        json!({"spaceId": space, "email": emails.1, "role": "editor"}),
        Some(users[0].1.clone()),
    )
    .await;
    trpc(
        "sharing.acceptInvite",
        json!({"token": invite["token"]}),
        Some(users[1].1.clone()),
    )
    .await;
    let space2 = if second_space {
        Some(create_space("Studio", users[0].1.clone()).await)
    } else {
        None
    };
    let mut reads = vec![(&space, &users[0].1), (&space, &users[1].1)];
    if let Some(s2) = &space2 {
        reads.push((s2, &users[0].1));
    }
    for (s, session) in reads {
        let answer = fork
            .send(
                "GET",
                &format!("/api/v1/spaces/{s}/projects"),
                &[("authorization", &format!("Bearer {session}"))],
                None,
            )
            .await;
        assert_eq!(answer.status, 200, "{}", answer.body);
    }
    let [
        (owner, _, claude, owner_token),
        (partner, _, codex, partner_token),
    ] = <[_; 2]>::try_from(users).expect("two users");
    world(
        space,
        space2,
        emails,
        [
            ("user.owner", owner),
            ("user.partner", partner),
            ("agent.owner", claude),
            ("agent.partner", codex),
        ],
        [owner_token, partner_token],
    )
}

/// The real server in process: `iwilldo_server::start_with` over a fresh
/// SQLite store in a temporary directory, serving the crate's whole router
/// (B2's seam under MCP and REST).
struct Real {
    running: tokio::sync::Mutex<iwilldo_server::Running>,
    state: iwilldo_server::SharedState,
    dir: std::path::PathBuf,
}

impl Drop for Real {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Clone)]
enum Backend {
    Real(Arc<Real>),
    Memory(Arc<Memory>),
}

/// IWillDo in process, on a local port: the real server (its store and
/// seam), or the in-memory double the unit tests use.
#[derive(Clone)]
pub struct Ours {
    backend: Backend,
    pub server: Server,
}

fn system_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Ours {
    /// The real server over an empty store.
    pub async fn start() -> Ours {
        Ours::start_over(|_| {}).await
    }

    /// The real server over the fork's data: the dump imported as
    /// `iwilldo-server import-wbd` does (`iwilldo_migrate::migrate`, then
    /// `ServerStore::import_dataset`).
    pub async fn start_imported(dump: &std::path::Path) -> Ours {
        let dump = iwilldo_migrate::WbdDump::open(dump).expect("a readable dump");
        Ours::start_over(move |store| {
            let opts = iwilldo_migrate::import::ImportOptions {
                now_ms: system_ms(),
                node: iwilldo_server::server_node(&store.server_id().expect("a server id")),
                tz: iwilldo_server::config::parse_tz("UTC").expect("UTC"),
            };
            let migration =
                iwilldo_migrate::import::migrate(&dump, &opts).expect("the dump imports");
            store
                .import_dataset(&migration.data)
                .expect("the import is stored");
        })
        .await
    }

    async fn start_over(prepare: impl FnOnce(&mut iwilldo_store::ServerStore)) -> Ours {
        use iwilldo_server::config::{self, Config, OidcConfig};
        static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("iwilldo-wbd-diff-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a data directory");
        let minute = std::time::Duration::from_secs(60);
        // Only agent tokens are used, so the issuer is never contacted.
        let config = Config {
            data_dir: dir.clone(),
            listen: "127.0.0.1:0".parse().expect("an address"),
            oidc: OidcConfig {
                issuer: "http://127.0.0.1:9/unused/".into(),
                audiences: vec!["iwilldo".into()],
                jwks_url: Some("http://127.0.0.1:9/unused/jwks".into()),
                leeway: minute,
                refresh_cooldown: minute,
                jwks_ttl: minute,
            },
            tz: config::parse_tz("UTC").expect("UTC"),
            max_body_bytes: config::DEFAULT_MAX_BODY_BYTES,
            purge_interval: config::DEFAULT_PURGE_INTERVAL,
            sse_keepalive: minute,
            // No rate limit, as the fork's container runs without one
            // (`WBD_RATE_LIMIT_ENABLED=false` in tools/old-ido).
            limits: config::Limits {
                rate_limit: None,
                ..config::Limits::default()
            },
        };
        let mut store = iwilldo_store::ServerStore::open(&config.db_path()).expect("a store");
        prepare(&mut store);
        // Every request gets a later millisecond than the one before, as
        // separate requests to the fork always do: rows of different calls
        // never share a creation time (search ties break by it).
        let clock = iwilldo_server::ManualClock::at_system_time();
        let tick = clock.clone();
        let options = iwilldo_server::ServerOptions {
            clock: clock.clock(),
            router: iwilldo_server::router,
        };
        let running = iwilldo_server::start_with(config, store, options)
            .await
            .expect("the server starts");
        let mut server = Server::new(&running.base_url());
        server.before = Some(Arc::new(move || {
            tick.set(system_ms().max(tick.now_ms() + 1));
        }));
        let state = running.state.clone();
        Ours {
            backend: Backend::Real(Arc::new(Real {
                running: tokio::sync::Mutex::new(running),
                state,
                dir,
            })),
            server,
        }
    }

    /// The in-memory double (`iwilldo_server::mcp::memory`): MCP and REST
    /// without the store.
    pub async fn start_memory() -> Ours {
        let memory = Arc::new(Memory::empty(Clock::System(0)));
        let app = axum::Router::new()
            .nest("/api/mcp", iwilldo_server::mcp::router_with(memory.clone()))
            .nest("/api/v1", iwilldo_server::rest::router_with(memory.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a local port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serves");
        });
        Ours {
            backend: Backend::Memory(memory),
            server: Server::new(&base),
        }
    }

    /// Which backend answers (for reports).
    pub fn kind(&self) -> &'static str {
        match self.backend {
            Backend::Real(_) => "the server (store-backed seam)",
            Backend::Memory(_) => "the in-memory double",
        }
    }

    /// Stops the real server cleanly.
    pub async fn stop(&self) {
        if let Backend::Real(real) = &self.backend {
            let _ = real.running.lock().await.stop().await;
        }
    }

    /// The same world as [`provision_fork`]'s, on our server.
    pub fn provision(&self, nonce: &str, case: u64, second_space: bool) -> World {
        match &self.backend {
            Backend::Real(real) => provision_real(real, nonce, case, second_space),
            Backend::Memory(memory) => provision_memory(memory, nonce, case, second_space),
        }
    }
}

/// Users, spaces, membership and agent tokens written straight into the
/// server's store (as the management API and `agent create` would); each
/// space gets its inbox from the server's upkeep on first access.
fn provision_real(real: &Real, nonce: &str, case: u64, second_space: bool) -> World {
    let emails = emails(nonce, case);
    let owner_token = format!("ours-owner-{nonce}-{case}");
    let partner_token = format!("ours-partner-{nonce}-{case}");
    let (owner_name, partner_name) = (
        format!("owner-{nonce}-{case}"),
        format!("partner-{nonce}-{case}"),
    );
    let now = system_ms();
    let mut store = real.state.store();
    let owner = store
        .upsert_user(&owner_name, &owner_name, &emails.0, true)
        .expect("the owner");
    let space = store.create_space(owner.id, "Home").expect("a space");
    store
        .invite(space.id, &partner_name, owner.id, now)
        .expect("an invite");
    let partner = store
        .upsert_user(&partner_name, &partner_name, &emails.1, true)
        .expect("the partner");
    let space2 = second_space.then(|| store.create_space(owner.id, "Studio").expect("a space"));
    let hash = iwilldo_server::auth::token_hash;
    let claude = store
        .create_agent(owner.id, "Claude", hash(&owner_token), now)
        .expect("an agent");
    let codex = store
        .create_agent(partner.id, "Codex", hash(&partner_token), now)
        .expect("an agent");
    world(
        space.id.to_string(),
        space2.map(|s| s.id.to_string()),
        emails,
        [
            ("user.owner", owner.id.to_string()),
            ("user.partner", partner.id.to_string()),
            ("agent.owner", claude.id.to_string()),
            ("agent.partner", codex.id.to_string()),
        ],
        [owner_token, partner_token],
    )
}

fn provision_memory(memory: &Memory, nonce: &str, case: u64, second_space: bool) -> World {
    {
        let emails = emails(nonce, case);
        let owner_token = format!("ours-owner-{nonce}-{case}");
        let partner_token = format!("ours-partner-{nonce}-{case}");
        let owner = memory.add_user(&owner_token, &emails.0, "Owner", Some("Claude"));
        let partner = memory.add_user(&partner_token, &emails.1, "Partner", Some("Codex"));
        let space = memory.add_space(&owner_token, "Home", &[partner_token.as_str()]);
        let space2 = second_space.then(|| memory.add_space(&owner_token, "Studio", &[]));
        let agent = |c: &iwilldo_server::Caller| match c {
            iwilldo_server::Caller::Agent { agent, .. } => agent.to_string(),
            iwilldo_server::Caller::User { .. } => String::new(),
        };
        world(
            space.to_string(),
            space2.map(|s| s.to_string()),
            emails,
            [
                ("user.owner", owner.user().to_string()),
                ("user.partner", partner.user().to_string()),
                ("agent.owner", agent(&owner)),
                ("agent.partner", agent(&partner)),
            ],
            [owner_token, partner_token],
        )
    }
}

/// One script's raw answers, and the names captured on this server.
pub struct Run {
    pub outcomes: Vec<Outcome>,
    /// Raw id → `<name>` (world variables and captures).
    pub names: BTreeMap<String, String>,
}

/// The id after `<needle> (` in `text`.
fn capture_text(text: &str, needle: &str) -> Option<String> {
    let pattern = format!("{needle} (");
    let mut from = 0;
    while let Some(at) = text[from..].find(&pattern) {
        let start = from + at;
        let boundary = start == 0 || text[..start].ends_with([' ', '\n', ']', '#']);
        let id = text.get(start + pattern.len()..start + pattern.len() + 36);
        if boundary
            && let Some(id) = id
            && id.len() == 36
            && text[start + pattern.len() + 36..].starts_with(')')
        {
            return Some(id.to_owned());
        }
        from = start + pattern.len();
    }
    None
}

fn capture_json(doc: &Value, path: &str) -> Option<String> {
    let mut current = doc;
    for segment in path.split('.') {
        current = match segment.parse::<usize>() {
            Ok(i) => current.get(i)?,
            Err(_) => current.get(segment)?,
        };
    }
    current.as_str().map(str::to_owned)
}

/// Runs a script against one server in its world, on `today`.
pub async fn run(server: &Server, world: &World, script: &Script, today: LocalDate) -> Run {
    let mut vars = world.vars.clone();
    let mut names: BTreeMap<String, String> = world
        .vars
        .iter()
        .filter(|(k, _)| !k.starts_with("email."))
        .map(|(k, v)| (v.clone(), format!("<{k}>")))
        .collect();
    let mut outcomes = Vec::new();
    for (n, step) in script.steps.iter().enumerate() {
        let lookup = |name: &str| {
            vars.get(name)
                .cloned()
                .or_else(|| date_expr(name, today))
                .unwrap_or_else(|| missing_id(name))
        };
        let token = |who: &Who| world.tokens.get(who).cloned();
        let bearer = |who: &Who| token(who).map(|t| format!("Bearer {t}"));
        let (outcome, captured) = match step {
            Step::Mcp {
                tool,
                who,
                args,
                capture,
            } => {
                let message = json!({"jsonrpc": "2.0", "id": n + 1, "method": "tools/call",
                    "params": {"name": tool, "arguments": substitute(args, &lookup)}});
                let auth = bearer(who);
                let mut headers =
                    vec![("content-type", "application/json"), ("accept", MCP_ACCEPT)];
                if let Some(a) = &auth {
                    headers.push(("authorization", a.as_str()));
                }
                let answer = server
                    .send(
                        "POST",
                        "/api/mcp",
                        &headers,
                        Some(message.to_string().into_bytes()),
                    )
                    .await;
                let doc: Value = serde_json::from_str(&answer.body).unwrap_or(Value::Null);
                let result = &doc["result"];
                let outcome = match (answer.status, result["content"][0]["text"].as_str()) {
                    (200, Some(text)) => Outcome::Tool {
                        is_error: result["isError"] == json!(true),
                        text: text.to_owned(),
                    },
                    _ => Outcome::Http {
                        status: answer.status,
                        headers: answer.headers,
                        body: doc,
                    },
                };
                let captured: Vec<(String, Option<String>)> = capture
                    .iter()
                    .map(|(name, needle)| {
                        let id = match &outcome {
                            Outcome::Tool {
                                is_error: false,
                                text,
                            } => capture_text(text, needle),
                            _ => None,
                        };
                        (name.clone(), id)
                    })
                    .collect();
                (outcome, captured)
            }
            Step::Rest {
                method,
                path,
                who,
                body,
                capture,
            } => {
                let path = format!("/api/v1{}", substitute_str(path, &lookup));
                let auth = bearer(who);
                let mut headers = vec![];
                if let Some(a) = &auth {
                    headers.push(("authorization", a.as_str()));
                }
                let bytes = body.as_ref().map(|b| {
                    headers.push(("content-type", "application/json"));
                    substitute(b, &lookup).to_string().into_bytes()
                });
                let answer = server.send(method, &path, &headers, bytes).await;
                let doc: Value = serde_json::from_str(&answer.body)
                    .unwrap_or_else(|_| Value::String(answer.body.clone()));
                let captured = capture
                    .iter()
                    .map(|(name, json_path)| (name.clone(), capture_json(&doc, json_path)))
                    .collect();
                let mut outcome = Outcome::Http {
                    status: answer.status,
                    headers: answer.headers,
                    body: doc,
                };
                crate::normalise::both_sides(&path, &mut outcome);
                (outcome, captured)
            }
            Step::Raw { who, body, headers } => {
                let auth = bearer(who);
                let mut list: Vec<(&str, &str)> = headers
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                if let Some(a) = &auth {
                    list.push(("authorization", a.as_str()));
                }
                let answer = server
                    .send(
                        "POST",
                        "/api/mcp",
                        &list,
                        Some(substitute_str(body, &lookup).into_bytes()),
                    )
                    .await;
                let doc: Value = if answer.body.is_empty() {
                    Value::String(String::new())
                } else {
                    serde_json::from_str(&answer.body)
                        .unwrap_or_else(|_| Value::String(answer.body.clone()))
                };
                (
                    Outcome::Http {
                        status: answer.status,
                        headers: answer.headers,
                        body: doc,
                    },
                    Vec::new(),
                )
            }
        };
        for (name, id) in captured {
            if let Some(id) = id {
                names
                    .entry(id.clone())
                    .or_insert_with(|| format!("<{name}>"));
                vars.insert(name, id);
            }
        }
        outcomes.push(outcome);
    }
    Run { outcomes, names }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_ids_after_titles() {
        let id = "01a29493-95a8-75cb-9fa2-ab172598faf5";
        let text = format!("Created 1 tasks:\n- [ ] t1 milk ({id}) · in Inbox\n## Week ({id})");
        assert_eq!(capture_text(&text, "t1 milk").as_deref(), Some(id));
        assert_eq!(capture_text(&text, "Week").as_deref(), Some(id));
        assert_eq!(capture_text(&text, "1 milk"), None);
        assert_eq!(
            capture_json(&json!({"task": {"id": "x"}}), "task.id").as_deref(),
            Some("x")
        );
    }
}
