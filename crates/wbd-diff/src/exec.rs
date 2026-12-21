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
        }
    }

    pub async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Answer {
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

/// Our server in process over the in-memory backend, on a local port.
#[derive(Clone)]
pub struct Ours {
    pub memory: Arc<Memory>,
    pub server: Server,
}

impl Ours {
    pub async fn start() -> Ours {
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
            memory,
            server: Server::new(&base),
        }
    }

    /// The same world as [`provision_fork`]'s, on our server.
    pub fn provision(&self, nonce: &str, case: u64, second_space: bool) -> World {
        let emails = emails(nonce, case);
        let owner_token = format!("ours-owner-{nonce}-{case}");
        let partner_token = format!("ours-partner-{nonce}-{case}");
        let owner = self
            .memory
            .add_user(&owner_token, &emails.0, "Owner", Some("Claude"));
        let partner = self
            .memory
            .add_user(&partner_token, &emails.1, "Partner", Some("Codex"));
        let space = self
            .memory
            .add_space(&owner_token, "Home", &[partner_token.as_str()]);
        let space2 = second_space.then(|| self.memory.add_space(&owner_token, "Studio", &[]));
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
