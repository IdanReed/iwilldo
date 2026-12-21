//! The loopback sign-in against a small fake identity provider (discovery,
//! an authorization endpoint that redirects at once, a token endpoint that
//! checks the PKCE verifier). The testkit signs in against dev-oidc too.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use iwilldo_core::effects::{AuthOperation, AuthResult};
use serde_json::json;

use super::*;

/// What the fake issuer saw of the authorization request.
#[derive(Clone, Debug, Default)]
struct Seen {
    authorize: HashMap<String, String>,
    token: HashMap<String, String>,
}

struct FakeIdp {
    issuer: String,
    seen: Arc<Mutex<Seen>>,
}

fn jwt(claims: &serde_json::Value) -> String {
    format!(
        "{}.{}.sig",
        URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}

fn query(s: &str) -> HashMap<String, String> {
    reqwest::Url::parse(&format!("x:/?{s}"))
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

impl FakeIdp {
    /// `published` overrides the issuer named in discovery.
    fn start(published: Option<&str>) -> FakeIdp {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let issuer = format!("{base}/application/o/iwilldo/");
        let published = published.map_or_else(|| issuer.clone(), str::to_owned);
        let seen = Arc::new(Mutex::new(Seen::default()));
        let state = Arc::clone(&seen);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let (base, published, seen) = (base.clone(), published.clone(), Arc::clone(&state));
                thread::spawn(move || serve(stream, &base, &published, &seen));
            }
        });
        FakeIdp { issuer, seen }
    }
}

fn serve(stream: TcpStream, base: &str, published: &str, seen: &Mutex<Seen>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let target = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        if header.trim().is_empty() {
            break;
        }
        if let Some(v) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let (path, q) = target.split_once('?').unwrap_or((&target, ""));
    let mut out = stream;
    let reply = |out: &mut TcpStream, status: &str, headers: &str, body: &str| {
        write!(
            out,
            "HTTP/1.1 {status}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    };
    match path {
        "/application/o/iwilldo/.well-known/openid-configuration" => {
            let doc = json!({
                "issuer": published,
                "authorization_endpoint": format!("{base}/application/o/authorize/"),
                "token_endpoint": format!("{base}/application/o/token/"),
            });
            reply(
                &mut out,
                "200 OK",
                "content-type: application/json\r\n",
                &doc.to_string(),
            );
        }
        "/application/o/authorize/" => {
            let params = query(q);
            seen.lock().unwrap().authorize = params.clone();
            let redirect = &params["redirect_uri"];
            let state = &params["state"];
            let location = match params.get("login_hint").map(String::as_str) {
                Some("deny") => format!("{redirect}?error=access_denied&state={state}"),
                Some("broken") => {
                    return reply(&mut out, "400 Bad Request", "", "bad client");
                }
                _ => format!("{redirect}?code=the-code&state={state}"),
            };
            reply(
                &mut out,
                "302 Found",
                &format!("location: {location}\r\n"),
                "",
            );
        }
        "/application/o/token/" => {
            let form = query(&String::from_utf8_lossy(&body));
            let authorize = {
                let mut seen = seen.lock().unwrap();
                seen.token = form.clone();
                seen.authorize.clone()
            };
            let verified = form.get("code").map(String::as_str) == Some("the-code")
                && form.get("code_verifier").map(|v| pkce_challenge(v))
                    == authorize.get("code_challenge").cloned()
                && form.get("redirect_uri") == authorize.get("redirect_uri");
            if !verified {
                let err = json!({"error": "invalid_grant", "error_description": "PKCE verification failed"});
                return reply(&mut out, "400 Bad Request", "", &err.to_string());
            }
            let claims = json!({
                "sub": "sub-alice",
                "preferred_username": "alice",
                "email": "alice@example.com",
                "nonce": authorize["nonce"],
            });
            let tokens = json!({
                "access_token": jwt(&json!({"sub": "sub-alice", "scope": "openid"})),
                "id_token": jwt(&claims),
                "refresh_token": "refresh-1",
                "token_type": "Bearer",
                "expires_in": 300,
            });
            reply(
                &mut out,
                "200 OK",
                "content-type: application/json\r\n",
                &tokens.to_string(),
            );
        }
        _ => reply(&mut out, "404 Not Found", "", ""),
    }
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn handler(browser: Browser) -> (AuthHandler, SessionStorage) {
    let storage = SessionStorage::memory(None);
    let options = AuthOptions {
        storage: storage.clone(),
        browser,
        sign_in_timeout: Duration::from_secs(10),
    };
    (AuthHandler::new(options).unwrap(), storage)
}

fn sign_in(issuer: &str) -> AuthOperation {
    AuthOperation::SignIn {
        issuer: issuer.to_owned(),
        client_id: "iwilldo".into(),
        redirect_uri: String::new(),
        scopes: vec!["openid".into(), "offline_access".into()],
    }
}

const NOW: i64 = 1_800_000_000_000;

#[test]
fn headless_sign_in_stores_the_session() {
    let idp = FakeIdp::start(None);
    let rt = rt();
    let (auth, storage) = handler(Browser::Headless {
        login_hint: "alice".into(),
    });
    let result = rt.block_on(auth.perform(sign_in(&idp.issuer), NOW));
    let AuthResult::Session { session } = result else {
        panic!("{result:?}");
    };
    assert_eq!(session.issuer, idp.issuer);
    assert_eq!(session.client_id, "iwilldo");
    assert!(session.token_endpoint.ends_with("/application/o/token/"));
    assert_eq!(session.refresh_token, "refresh-1");
    assert_eq!(session.expires_at, NOW + 300_000);
    assert_eq!(
        (
            session.subject.as_str(),
            session.username.as_str(),
            session.email.as_str()
        ),
        ("sub-alice", "alice", "alice@example.com")
    );
    assert_eq!(storage.load(), Ok(Some(session.clone())));

    // The request was a loopback PKCE request.
    let seen = idp.seen.lock().unwrap().clone();
    let redirect = &seen.authorize["redirect_uri"];
    assert!(
        redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"),
        "{redirect}"
    );
    assert_eq!(seen.authorize["code_challenge_method"], "S256");
    assert_eq!(seen.authorize["scope"], "openid offline_access");
    assert_eq!(seen.authorize["response_type"], "code");
    assert_eq!(seen.token["grant_type"], "authorization_code");
    assert_eq!(seen.token["client_id"], "iwilldo");
    assert_eq!(seen.token["code_verifier"].len(), 43);

    // Load, Store and SignOut work on the same storage.
    assert_eq!(
        rt.block_on(auth.perform(AuthOperation::Load, NOW)),
        AuthResult::Session {
            session: session.clone()
        }
    );
    let mut refreshed = session;
    refreshed.access_token = "fresh".into();
    assert_eq!(
        rt.block_on(auth.perform(
            AuthOperation::Store {
                session: refreshed.clone()
            },
            NOW
        )),
        AuthResult::Done
    );
    assert_eq!(storage.load(), Ok(Some(refreshed)));
    assert_eq!(
        rt.block_on(auth.perform(AuthOperation::SignOut, NOW)),
        AuthResult::Done
    );
    assert_eq!(
        rt.block_on(auth.perform(AuthOperation::Load, NOW)),
        AuthResult::None
    );
}

/// A browser that first opens a stale tab and asks for a favicon, then
/// follows the real URL.
fn clumsy_browser(rt: &tokio::runtime::Runtime) -> (Browser, Arc<Mutex<Vec<String>>>) {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&opened);
    let handle = rt.handle().clone();
    let open: Opener = Arc::new(move |url: &str| {
        log.lock().unwrap().push(url.to_owned());
        let url = url.to_owned();
        handle.spawn(async move {
            let redirect = reqwest::Url::parse(&url)
                .unwrap()
                .query_pairs()
                .find(|(k, _)| k == "redirect_uri")
                .unwrap()
                .1
                .into_owned();
            let origin = redirect.trim_end_matches("/callback").to_owned();
            let client = reqwest::Client::new();
            let favicon = client
                .get(format!("{origin}/favicon.ico"))
                .send()
                .await
                .unwrap();
            assert_eq!(favicon.status(), 404);
            let stale = client
                .get(format!("{redirect}?code=old&state=stale"))
                .send()
                .await
                .unwrap();
            assert_eq!(stale.status(), 400);
            let done = client.get(&url).send().await.unwrap();
            assert!(done.text().await.unwrap().contains("signed in"));
        });
        Ok(())
    });
    (Browser::Custom(open), opened)
}

#[test]
fn the_browser_comes_back_through_stale_tabs() {
    let idp = FakeIdp::start(None);
    let rt = rt();
    let (browser, opened) = clumsy_browser(&rt);
    let (auth, _) = handler(browser);
    let result = rt.block_on(auth.perform(sign_in(&idp.issuer), NOW));
    assert!(matches!(result, AuthResult::Session { .. }), "{result:?}");
    let opened = opened.lock().unwrap();
    assert_eq!(opened.len(), 1);
    assert!(opened[0].contains("code_challenge="), "{}", opened[0]);
}

#[test]
fn a_denied_sign_in_is_cancelled_and_stores_nothing() {
    let idp = FakeIdp::start(None);
    let (auth, storage) = handler(Browser::Headless {
        login_hint: "deny".into(),
    });
    let result = rt().block_on(auth.perform(sign_in(&idp.issuer), NOW));
    assert_eq!(result, AuthResult::Cancelled);
    assert_eq!(storage.load(), Ok(None));
}

#[test]
fn failures_are_errors_with_a_reason() {
    let rt = rt();
    // The issuer refuses to redirect (a misconfigured client).
    let idp = FakeIdp::start(None);
    let (auth, _) = handler(Browser::Headless {
        login_hint: "broken".into(),
    });
    let result = rt.block_on(auth.perform(sign_in(&idp.issuer), NOW));
    assert!(
        matches!(&result, AuthResult::Error { message } if message.contains("400")),
        "{result:?}"
    );

    // Discovery names another issuer.
    let idp = FakeIdp::start(Some("https://elsewhere/"));
    let (auth, _) = handler(Browser::Headless {
        login_hint: "alice".into(),
    });
    let result = rt.block_on(auth.perform(sign_in(&idp.issuer), NOW));
    assert!(
        matches!(&result, AuthResult::Error { message } if message.contains("elsewhere")),
        "{result:?}"
    );

    // Nobody there.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let result = rt.block_on(auth.perform(sign_in(&format!("http://127.0.0.1:{port}/o/")), NOW));
    assert!(
        matches!(&result, AuthResult::Error { message } if message.contains("can't reach")),
        "{result:?}"
    );

    // The browser never comes back.
    let idp = FakeIdp::start(None);
    let storage = SessionStorage::memory(None);
    let auth = AuthHandler::new(AuthOptions {
        storage,
        browser: Browser::Custom(Arc::new(|_: &str| Ok(()))),
        sign_in_timeout: Duration::from_millis(200),
    })
    .unwrap();
    let result = rt.block_on(auth.perform(sign_in(&idp.issuer), NOW));
    assert!(
        matches!(&result, AuthResult::Error { message } if message.contains("timed out")),
        "{result:?}"
    );

    // The browser can't be opened.
    let auth = AuthHandler::new(AuthOptions::new(
        SessionStorage::memory(None),
        Browser::Custom(Arc::new(|_: &str| Err("no browser here".into()))),
    ))
    .unwrap();
    let result = rt.block_on(auth.perform(sign_in(&idp.issuer), NOW));
    assert_eq!(
        result,
        AuthResult::Error {
            message: "no browser here".into()
        }
    );
}

#[test]
fn pkce_and_claims_helpers() {
    // RFC 7636 appendix B.
    assert_eq!(
        pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    let token = random_token();
    assert_eq!(token.len(), 43);
    assert_ne!(token, random_token());
    let claims = claims(&jwt(&json!({"sub": "s", "email": "e"}))).unwrap();
    assert_eq!(claims["sub"], "s");
    assert_eq!(super::claims("not-a-jwt"), None);
}
