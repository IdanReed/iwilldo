//! The core's `Auth` effect on the desktop (PLAN §4 "Desktop login", RFC
//! 8252): OIDC Authorization Code + PKCE with a loopback redirect.
//!
//! `SignIn`:
//! 1. discovery (`<issuer>/.well-known/openid-configuration`);
//! 2. a listener on `127.0.0.1:<free port>`, so the redirect is
//!    `http://127.0.0.1:<port>/callback` (Authentik's `iwilldo` app allows
//!    that pattern; so does dev-oidc);
//! 3. the browser opens the authorization URL (`S256` challenge, `state`,
//!    `nonce`); [`Browser::Headless`] follows the issuer's redirect itself
//!    instead, for testkit and scripts against dev-oidc;
//! 4. the callback's `state` is checked, the code exchanged with the
//!    verifier, the ID token's `nonce` checked;
//! 5. the session (tokens, `token_endpoint`, `sub`, `preferred_username`,
//!    `email`) is stored ([`crate::session`]) and returned.
//!
//! `Load`, `Store` and `SignOut` read, replace and forget the stored
//! session. The core refreshes tokens itself (with `Http`), but on the
//! desktop every process of a profile shares the stored session (review
//! M2 #1), so the runtime routes the core's refresh POSTs through
//! [`AuthHandler::refresh`]: under `session.lock` it re-reads the stored
//! session, uses the refresh token stored there if another process rotated
//! it (or answers with that process's fresh access token without asking
//! the issuer), stores the new session before letting go, and forgets the
//! stored session only if it holds the very refresh token the issuer
//! refused. `Store` also runs under the lock and never replaces a newer
//! session of the same user with an older one.

use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use crux_http::protocol::{HttpRequest, HttpResponse, HttpResult};
use iwilldo_core::effects::{AuthOperation, AuthResult, AuthSession};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

use crate::session::SessionStorage;

/// The loopback redirect's path (dev-oidc's `DEFAULT_LOOPBACK_PATH`).
pub const CALLBACK_PATH: &str = "/callback";
/// A stored access token valid for longer than this is handed out instead
/// of refreshing (the core's `TOKEN_MARGIN_MS`).
pub const REFRESH_MARGIN_MS: i64 = 60_000;
/// How long sign-in waits for the browser to come back.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// Opens a URL in a browser; `Err` if it couldn't.
pub type Opener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// How sign-in reaches the user.
#[derive(Clone)]
pub enum Browser {
    /// The desktop's browser (`xdg-open`).
    System,
    /// The shell opens it (the CLI also prints the URL).
    Custom(Opener),
    /// No browser: the runtime requests the authorization URL itself with
    /// this `login_hint` and follows the issuer's redirect to its own
    /// listener. dev-oidc signs a hinted user in without a page.
    Headless { login_hint: String },
}

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Browser::System => f.write_str("System"),
            Browser::Custom(_) => f.write_str("Custom"),
            Browser::Headless { login_hint } => write!(f, "Headless({login_hint})"),
        }
    }
}

/// Opens `url` in the default browser, through the shell's own open
/// ([`crate::windows::open_url`]) and never a `cmd` line.
///
/// # Errors
/// If it isn't a web or mail link, or nothing opened it.
#[cfg(windows)]
pub fn xdg_open(url: &str) -> Result<(), String> {
    crate::windows::open_url(url)
}

/// Opens `url` in the default browser: `xdg-open url`, detached.
///
/// # Errors
/// If `xdg-open` can't be started.
#[cfg(not(windows))]
pub fn xdg_open(url: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("can't run xdg-open: {e}"))
}

#[derive(Clone, Debug)]
pub struct AuthOptions {
    pub storage: SessionStorage,
    pub browser: Browser,
    pub sign_in_timeout: Duration,
}

impl AuthOptions {
    pub fn new(storage: SessionStorage, browser: Browser) -> AuthOptions {
        AuthOptions {
            storage,
            browser,
            sign_in_timeout: SIGN_IN_TIMEOUT,
        }
    }
}

/// Performs `Auth` requests.
pub struct AuthHandler {
    options: AuthOptions,
    /// Where `session.lock` lives (the session file's directory), shared
    /// by every process of the profile. `None`: no cross-process lock.
    lock_dir: Option<PathBuf>,
    /// Follows no redirects: the authorization redirect is the answer.
    http: reqwest::Client,
}

impl AuthHandler {
    /// # Errors
    /// If the HTTP client can't be built.
    pub fn new(options: AuthOptions) -> Result<AuthHandler, reqwest::Error> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(crate::http::REQUEST_TIMEOUT)
            .user_agent(crate::http::USER_AGENT)
            .build()?;
        Ok(AuthHandler {
            options,
            lock_dir: None,
            http,
        })
    }

    /// Serialises refreshes and session writes with the other processes
    /// of the profile through `<dir>/session.lock`.
    #[must_use]
    pub fn with_lock_dir(mut self, dir: PathBuf) -> AuthHandler {
        self.lock_dir = Some(dir);
        self
    }

    pub fn storage(&self) -> &SessionStorage {
        &self.options.storage
    }

    /// Performs one request; `now_ms` is the runtime's clock (for
    /// `expires_at`).
    pub async fn perform(&self, operation: AuthOperation, now_ms: i64) -> AuthResult {
        let storage = self.options.storage.clone();
        match operation {
            AuthOperation::Load => match blocking(move || storage.load()).await {
                Ok(Some(session)) => AuthResult::Session { session },
                Ok(None) => AuthResult::None,
                Err(message) => AuthResult::Error { message },
            },
            AuthOperation::Store { session } => {
                let lock = self.lock().await;
                let result = blocking(move || {
                    // The core stores what a refresh answered, and every
                    // refresh went through `refresh`, which stored it first
                    // under this lock. Another refresh token of the same
                    // user stored now is therefore newer (another process
                    // rotated it since): keep it. Writing this one back
                    // would hand out a revoked token.
                    if let Ok(Some(stored)) = storage.load()
                        && stored.subject == session.subject
                        && stored.issuer == session.issuer
                        && stored.refresh_token != session.refresh_token
                    {
                        return Ok(());
                    }
                    storage.store(&session)
                })
                .await;
                drop(lock);
                match result {
                    Ok(()) => AuthResult::Done,
                    Err(message) => AuthResult::Error { message },
                }
            }
            AuthOperation::SignOut => match blocking(move || storage.clear()).await {
                Ok(()) => AuthResult::Done,
                Err(message) => AuthResult::Error { message },
            },
            AuthOperation::SignIn {
                issuer,
                client_id,
                redirect_uri: _,
                scopes,
            } => match self.sign_in(&issuer, &client_id, &scopes, now_ms).await {
                Ok(session) => {
                    let stored = session.clone();
                    match blocking(move || storage.store(&stored)).await {
                        Ok(()) => AuthResult::Session { session },
                        Err(message) => AuthResult::Error {
                            message: format!("signed in, but the session can't be kept: {message}"),
                        },
                    }
                }
                Err(SignInError::Cancelled) => AuthResult::Cancelled,
                Err(SignInError::Failed(message)) => AuthResult::Error { message },
            },
        }
    }

    /// Holds the profile's `session.lock` (if it has a lock dir).
    async fn lock(&self) -> Option<crate::SyncLock> {
        match &self.lock_dir {
            Some(dir) => {
                crate::http::acquire_file(dir.clone(), crate::lock::SESSION_LOCK_FILE).await
            }
            None => None,
        }
    }

    /// Performs the core's token refresh (`request`, a form POST with
    /// `grant_type=refresh_token`) for a profile whose processes share the
    /// stored session, under `session.lock`:
    ///
    /// 1. the stored session is read again;
    /// 2. if it holds another refresh token (another process rotated the
    ///    one this process presents), that one is used instead, or, when its
    ///    access token is still good for [`REFRESH_MARGIN_MS`], the answer is
    ///    made from it without asking the issuer;
    /// 3. a new token is stored before the lock is released (the answer
    ///    always names the refresh token in use, so the core keeps it);
    /// 4. a refused refresh token forgets the stored session only if it is
    ///    still the one refused.
    ///
    /// Every completed exchange answers `Ok`, like [`crate::http::perform`].
    pub async fn refresh(
        &self,
        client: &reqwest::Client,
        request: &HttpRequest,
        now_ms: i64,
    ) -> HttpResult {
        let lock = self.lock().await;
        let storage = self.options.storage.clone();
        let stored = blocking(move || storage.load()).await.ok().flatten();
        let mut form = crate::http::form(&request.body);
        let presented = form
            .iter()
            .find(|(k, _)| k == "refresh_token")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let mut request = request.clone();
        let mut used = presented.clone();
        if let Some(s) = &stored
            && !s.refresh_token.is_empty()
            && s.refresh_token != presented
        {
            if s.expires_at > now_ms + REFRESH_MARGIN_MS {
                return token_answer(s, now_ms);
            }
            used = s.refresh_token.clone();
            for (k, v) in &mut form {
                if k == "refresh_token" {
                    v.clone_from(&used);
                }
            }
            request.body = crate::http::encode_form(&form);
        }
        let mut result = crate::http::perform(client, &request).await;
        if let HttpResult::Ok(response) = &mut result {
            if (200..300).contains(&response.status) {
                if let Some((body, session)) = refreshed(&response.body, &used, stored, now_ms) {
                    response.body = body;
                    if let Some(session) = session {
                        let storage = self.options.storage.clone();
                        let _ = blocking(move || storage.store(&session)).await;
                    }
                }
            } else if matches!(response.status, 400 | 401) {
                // The issuer refused `used`: forget the stored session only
                // if that is what it holds (compare and delete, under the
                // lock).
                let storage = self.options.storage.clone();
                let _ = blocking(move || match storage.load() {
                    Ok(Some(s)) if s.refresh_token == used => storage.clear(),
                    _ => Ok(()),
                })
                .await;
            }
        }
        drop(lock);
        result
    }

    async fn sign_in(
        &self,
        issuer: &str,
        client_id: &str,
        scopes: &[String],
        now_ms: i64,
    ) -> Result<AuthSession, SignInError> {
        let discovery = self.discover(issuer).await?;
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| fail(format!("can't listen for the sign-in redirect: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| fail(e.to_string()))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
        let verifier = random_token();
        let state = random_token();
        let nonce = random_token();
        let scope = if scopes.is_empty() {
            "openid profile email offline_access".to_owned()
        } else {
            scopes.join(" ")
        };
        let mut url = reqwest::Url::parse(&discovery.authorization_endpoint)
            .map_err(|e| fail(format!("authorization endpoint: {e}")))?;
        url.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &scope)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &pkce_challenge(&verifier))
            .append_pair("code_challenge_method", "S256");

        let (headless_tx, mut headless_rx) = tokio::sync::mpsc::channel::<String>(1);
        match &self.options.browser {
            Browser::System => xdg_open(url.as_str()).map_err(fail)?,
            Browser::Custom(open) => open(url.as_str()).map_err(fail)?,
            Browser::Headless { login_hint } => {
                url.query_pairs_mut().append_pair("login_hint", login_hint);
                let url = url.to_string();
                let expected = format!("127.0.0.1:{port}");
                tokio::spawn(async move {
                    // A browser: follow the redirect to our listener.
                    let browser = reqwest::Client::builder()
                        .timeout(crate::http::REQUEST_TIMEOUT)
                        .build();
                    let outcome = match browser {
                        Ok(b) => b.get(&url).send().await,
                        Err(e) => Err(e),
                    };
                    let problem = match outcome {
                        Ok(r) if r.url().authority() == expected => return,
                        Ok(r) => {
                            let status = r.status();
                            let body = r.text().await.unwrap_or_default();
                            format!("the issuer answered {status} without redirecting: {body}")
                        }
                        Err(e) => format!("the authorization request failed: {e}"),
                    };
                    let _ = headless_tx.send(problem).await;
                });
            }
        }

        let callback = tokio::select! {
            callback = wait_for_callback(&listener, &state) => callback?,
            Some(problem) = headless_rx.recv() => return Err(fail(problem)),
            () = tokio::time::sleep(self.options.sign_in_timeout) => {
                return Err(fail("sign-in timed out: the browser never came back"));
            }
        };
        let code = match callback {
            Callback::Code(code) => code,
            Callback::Denied => return Err(SignInError::Cancelled),
            Callback::Error(e) => return Err(fail(e)),
        };

        let tokens = self
            .token(
                &discovery.token_endpoint,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("redirect_uri", &redirect_uri),
                    ("code_verifier", &verifier),
                    ("client_id", client_id),
                ],
            )
            .await?;
        let id_claims = tokens.id_token.as_deref().and_then(claims);
        if let Some(id) = &id_claims
            && id["nonce"].as_str().is_some_and(|n| n != nonce)
        {
            return Err(fail("the ID token's nonce doesn't match"));
        }
        let claims = id_claims
            .or_else(|| claims(&tokens.access_token))
            .unwrap_or(Value::Null);
        let text = |k: &str| claims[k].as_str().unwrap_or_default().to_owned();
        Ok(AuthSession {
            issuer: issuer.to_owned(),
            client_id: client_id.to_owned(),
            token_endpoint: discovery.token_endpoint,
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token.unwrap_or_default(),
            expires_at: now_ms + tokens.expires_in.unwrap_or(300) * 1000,
            subject: text("sub"),
            username: text("preferred_username"),
            email: text("email"),
        })
    }

    async fn discover(&self, issuer: &str) -> Result<Discovery, SignInError> {
        let url = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        let response = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| fail(format!("can't reach the identity provider: {e}")))?;
        if !response.status().is_success() {
            return Err(fail(format!(
                "the identity provider's discovery answered {}",
                response.status()
            )));
        }
        let doc: Value = response
            .json()
            .await
            .map_err(|e| fail(format!("discovery: {e}")))?;
        let field = |k: &str| {
            doc[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| fail(format!("discovery has no {k}")))
        };
        let published = field("issuer")?;
        if published.trim_end_matches('/') != issuer.trim_end_matches('/') {
            return Err(fail(format!(
                "discovery names issuer {published}, not {issuer}"
            )));
        }
        Ok(Discovery {
            authorization_endpoint: field("authorization_endpoint")?,
            token_endpoint: field("token_endpoint")?,
        })
    }

    async fn token(&self, endpoint: &str, form: &[(&str, &str)]) -> Result<Tokens, SignInError> {
        let response = self
            .http
            .post(endpoint)
            .form(form)
            .send()
            .await
            .map_err(|e| fail(format!("token request: {e}")))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|e| fail(format!("token response: {e}")))?;
        if !status.is_success() {
            return Err(fail(format!(
                "the identity provider refused the code ({status}): {} {}",
                body["error"].as_str().unwrap_or_default(),
                body["error_description"].as_str().unwrap_or_default()
            )));
        }
        let access_token = body["access_token"]
            .as_str()
            .ok_or_else(|| fail("the token response has no access_token"))?
            .to_owned();
        Ok(Tokens {
            access_token,
            refresh_token: body["refresh_token"].as_str().map(str::to_owned),
            id_token: body["id_token"].as_str().map(str::to_owned),
            expires_in: body["expires_in"].as_i64(),
        })
    }
}

/// A token endpoint answer made from a stored session (another process's
/// fresh refresh).
fn token_answer(session: &AuthSession, now_ms: i64) -> HttpResult {
    let body = serde_json::json!({
        "access_token": session.access_token,
        "refresh_token": session.refresh_token,
        "token_type": "Bearer",
        "expires_in": (session.expires_at - now_ms) / 1000,
    });
    HttpResult::Ok(HttpResponse {
        status: 200,
        headers: vec![crux_http::protocol::HttpHeader {
            name: "content-type".to_owned(),
            value: "application/json".to_owned(),
        }],
        body: serde_json::to_vec(&body).unwrap_or_default(),
    })
}

/// A successful token answer: its body naming the refresh token in use
/// (`used` when the issuer didn't rotate it), and the session to store
/// (`stored` with the new tokens; none without a stored base).
fn refreshed(
    body: &[u8],
    used: &str,
    stored: Option<AuthSession>,
    now_ms: i64,
) -> Option<(Vec<u8>, Option<AuthSession>)> {
    let mut json: Value = serde_json::from_slice(body).ok()?;
    let access = json["access_token"].as_str()?.to_owned();
    if json["refresh_token"].as_str().is_none_or(str::is_empty) {
        json["refresh_token"] = Value::String(used.to_owned());
    }
    let refresh = json["refresh_token"].as_str().unwrap_or(used).to_owned();
    let expires_in = json["expires_in"].as_i64().unwrap_or(300);
    let session = stored.map(|s| AuthSession {
        access_token: access,
        refresh_token: refresh,
        expires_at: now_ms + expires_in * 1000,
        ..s
    });
    Some((serde_json::to_vec(&json).ok()?, session))
}

struct Discovery {
    authorization_endpoint: String,
    token_endpoint: String,
}

struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: Option<i64>,
}

enum SignInError {
    Cancelled,
    Failed(String),
}

fn fail(message: impl Into<String>) -> SignInError {
    SignInError::Failed(message.into())
}

enum Callback {
    Code(String),
    /// The user said no (`error=access_denied`).
    Denied,
    Error(String),
}

/// Serves the listener until a `/callback` request carrying `state` comes
/// in (other requests — a favicon, a stale tab — get a 404 or 400 and the
/// wait goes on).
async fn wait_for_callback(listener: &TcpListener, state: &str) -> Result<Callback, SignInError> {
    loop {
        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|e| fail(format!("sign-in redirect: {e}")))?;
        let mut head = Vec::new();
        let mut buf = [0u8; 2048];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 16 * 1024 {
            match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf)).await {
                Ok(Ok(n)) if n > 0 => head.extend_from_slice(&buf[..n]),
                _ => break,
            }
        }
        let head = String::from_utf8_lossy(&head);
        let target = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or_default();
        let url = reqwest::Url::parse(&format!("http://127.0.0.1{target}")).ok();
        if url.as_ref().is_none_or(|u| u.path() != CALLBACK_PATH) {
            let _ = respond(&mut stream, 404, "Not found", "Nothing here.").await;
            continue;
        }
        let params: HashMap<String, String> = url
            .map(|u| u.query_pairs().into_owned().collect())
            .unwrap_or_default();
        if params.get("state").map(String::as_str) != Some(state) {
            let _ = respond(
                &mut stream,
                400,
                "Sign-in failed",
                "This sign-in link is stale. Start signing in again from IWillDo.",
            )
            .await;
            continue;
        }
        if let Some(error) = params.get("error") {
            let description = params.get("error_description").cloned().unwrap_or_default();
            let _ = respond(
                &mut stream,
                200,
                "Sign-in cancelled",
                "You can close this tab and return to IWillDo.",
            )
            .await;
            return Ok(if error == "access_denied" {
                Callback::Denied
            } else {
                Callback::Error(format!("sign-in failed: {error} {description}"))
            });
        }
        let Some(code) = params.get("code") else {
            let _ = respond(&mut stream, 400, "Sign-in failed", "No code came back.").await;
            return Ok(Callback::Error("the redirect carried no code".into()));
        };
        let _ = respond(
            &mut stream,
            200,
            "Signed in",
            "You're signed in to IWillDo. You can close this tab.",
        )
        .await;
        return Ok(Callback::Code(code.clone()));
    }
}

async fn respond(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    title: &str,
    text: &str,
) -> std::io::Result<()> {
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>{title}</title>\
         <body style=\"font-family:sans-serif;margin:3em\"><h1>{title}</h1><p>{text}</p>"
    );
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    };
    stream
        .write_all(
            format!(
                "HTTP/1.1 {status} {reason}\r\ncontent-type: text/html; charset=utf-8\r\n\
                 content-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await?;
    stream.shutdown().await
}

/// A JWT's payload, unverified (the server verifies tokens; the device only
/// reads its own identity from them).
pub fn claims(jwt: &str) -> Option<Value> {
    let payload = jwt.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}

/// RFC 7636 `S256`.
pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 32 random bytes, base64url (43 characters: a valid PKCE verifier).
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("OS randomness");
    URL_SAFE_NO_PAD.encode(bytes)
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
}

#[cfg(test)]
mod tests;
