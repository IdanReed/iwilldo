//! The login half of the issuer: Authorization Code + PKCE, refresh tokens
//! with rotation, revocation and end-session, at Authentik's paths. See
//! `docs/server.md` §dev-oidc for the client's view.
//!
//! What mirrors Authentik (`authentik/providers/oauth2`):
//! - **Codes** are 32 hex characters, valid for [`Settings::code_ttl_secs`]
//!   (`access_code_validity`, default `minutes=1`), and single use. A failed
//!   exchange (wrong verifier, wrong redirect) does not consume the code.
//! - **Token errors** are `400 {"error", "error_description"}` with
//!   `Cache-Control: no-store`. A `redirect_uri` outside the allow-list is
//!   `invalid_client`; anything wrong with the grant itself is `invalid_grant`.
//! - **Refresh tokens** (128 opaque characters) are issued only when
//!   `offline_access` was granted. A refresh keeps the grant's scopes, needs
//!   `offline_access`, and rotates the refresh token when it expires within
//!   [`Settings::refresh_token_threshold_secs`] (0 = always, the model
//!   default; Authentik's admin form pre-fills `hours=1`, which in practice
//!   means "no rotation"), revoking the old one. Presenting a revoked refresh
//!   token is `invalid_grant` and counts as a reuse (Authentik records a
//!   `suspicious_request` event; it does not revoke the rest of the family).
//! - **ID token** = the access token's claims minus `azp`, `uid` and `scope`.
//!   The authorization request's `nonce` goes into both tokens of the code
//!   exchange and into neither on refresh.
//! - **Scopes**: none requested means every supported scope; unknown ones are
//!   dropped. Profile claims need `profile`, `email`/`email_verified` need
//!   `email`.
//!
//! Stricter than Authentik, to catch client bugs early: PKCE with `S256` and
//! a `state` are required, and the token request's `redirect_uri` must equal
//! the authorization request's.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use axum::body::Bytes;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{Error, Issuer, TokenSpec, now_secs, random_hex};

/// The app's redirect URI (Android `appAuthRedirectScheme`, iOS URL type).
pub const DEFAULT_REDIRECT_URI: &str = "com.idanreed.iwilldo:/oauth2redirect";

/// The desktop's loopback redirect path (RFC 8252 §7.3): any port on
/// `http://127.0.0.1:<port>`, as the Authentik application's regex redirect
/// `http://127\.0\.0\.1:\d+/callback` allows (PLAN §4).
pub const DEFAULT_LOOPBACK_PATH: &str = "/callback";

/// Scopes the provider has mappings for, in Authentik's default set.
pub const SCOPES: [&str; 4] = ["openid", "email", "profile", "offline_access"];

const OFFLINE_ACCESS: &str = "offline_access";

/// Someone who can sign in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    /// `sub` (Authentik's default is a hash of the user id; any stable string works).
    pub sub: String,
    /// `preferred_username`, `name`, `given_name`, `nickname`.
    pub username: String,
    pub email: String,
}

impl User {
    /// `username` as both `sub` and username, with `<username>@example.com`.
    pub fn new(username: impl Into<String>) -> Self {
        let username = username.into();
        User {
            sub: username.clone(),
            email: format!("{username}@example.com"),
            username,
        }
    }

    pub fn with_email(mut self, email: impl Into<String>) -> Self {
        self.email = email.into();
        self
    }

    pub fn with_sub(mut self, sub: impl Into<String>) -> Self {
        self.sub = sub.into();
        self
    }

    /// `USERNAME[:EMAIL[:SUB]]`, e.g. `alice`, `alice:alice@home.lan`,
    /// `alice:alice@home.lan:8d3f…`.
    pub fn parse(spec: &str) -> Result<User, Error> {
        let mut parts = spec.splitn(3, ':');
        let username = parts.next().unwrap_or_default().trim();
        if username.is_empty() {
            return Err(Error(format!(
                "user {spec:?}: expected USERNAME[:EMAIL[:SUB]]"
            )));
        }
        let mut user = User::new(username);
        if let Some(email) = parts.next().map(str::trim).filter(|e| !e.is_empty()) {
            user.email = email.to_owned();
        }
        if let Some(sub) = parts.next().map(str::trim).filter(|s| !s.is_empty()) {
            user.sub = sub.to_owned();
        }
        Ok(user)
    }

    fn spec(&self) -> TokenSpec {
        TokenSpec::new(&self.sub)
            .username(&self.username)
            .email(&self.email)
    }
}

/// The provider's settings (Authentik: the OAuth2 provider form).
#[derive(Clone, Debug)]
pub struct Settings {
    /// Exact-match allow-list for `redirect_uri` and `post_logout_redirect_uri`.
    pub redirect_uris: Vec<String>,
    /// Also allow `http://127.0.0.1:<any port><path>` (the desktop's loopback
    /// redirect); `None` allows only [`Settings::redirect_uris`].
    pub loopback_path: Option<String>,
    /// Users offered by the picker. A `login_hint` naming anyone else signs
    /// in an ad-hoc [`User::new`]`(hint)`.
    pub users: Vec<User>,
    /// The browser session: authorization requests without a `login_hint`
    /// sign this user in without any page. `None` shows the picker.
    pub logged_in: Option<User>,
    /// Access and ID token lifetime and `expires_in` (Authentik:
    /// `access_token_validity`; its admin form pre-fills `minutes=5`).
    /// Zero or negative issues already-expired tokens.
    pub access_token_ttl_secs: i64,
    /// `refresh_token_validity` (`days=30`).
    pub refresh_token_ttl_secs: i64,
    /// Rotate on refresh when the refresh token expires within this many
    /// seconds; 0 rotates every time (`refresh_token_threshold`).
    pub refresh_token_threshold_secs: i64,
    /// `access_code_validity` (`minutes=1`).
    pub code_ttl_secs: i64,
    /// Log every authorization and token request to stderr.
    pub verbose: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            redirect_uris: vec![DEFAULT_REDIRECT_URI.to_owned()],
            loopback_path: Some(DEFAULT_LOOPBACK_PATH.to_owned()),
            users: Vec::new(),
            logged_in: None,
            access_token_ttl_secs: 300,
            refresh_token_ttl_secs: 30 * 24 * 3600,
            refresh_token_threshold_secs: 0,
            code_ttl_secs: 60,
            verbose: false,
        }
    }
}

impl Settings {
    /// Whether `uri` may be a `redirect_uri` or `post_logout_redirect_uri`:
    /// an exact entry of [`Settings::redirect_uris`], or the loopback pattern
    /// `http://127.0.0.1:<port><loopback_path>` (port 1–65535 in plain
    /// decimal, nothing after the path).
    pub fn allows_redirect(&self, uri: &str) -> bool {
        if self.redirect_uris.iter().any(|u| u == uri) {
            return true;
        }
        let Some(path) = &self.loopback_path else {
            return false;
        };
        let Some(rest) = uri.strip_prefix("http://127.0.0.1:") else {
            return false;
        };
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let (port, tail) = rest.split_at(digits);
        !port.starts_with('0') && port.parse::<u16>().is_ok_and(|p| p > 0) && tail == path
    }

    /// The user a `login_hint` names (by username or `sub`), or an ad-hoc one.
    pub fn user(&self, hint: &str) -> User {
        self.users
            .iter()
            .chain(self.logged_in.iter())
            .find(|u| u.username == hint || u.sub == hint)
            .cloned()
            .unwrap_or_else(|| User::new(hint))
    }
}

/// A random PKCE `code_verifier` (64 characters, RFC 7636 §4.1).
pub fn pkce_verifier() -> String {
    let mut buf = [0u8; 48];
    getrandom::fill(&mut buf).expect("OS randomness");
    URL_SAFE_NO_PAD.encode(buf)
}

/// The `S256` `code_challenge` for `verifier`.
pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn is_unreserved(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~')
}

/// RFC 7636 §4.1: 43–128 unreserved characters.
fn valid_verifier(v: &str) -> bool {
    (43..=128).contains(&v.len()) && v.chars().all(is_unreserved)
}

/// An `S256` challenge is base64url (no padding) of 32 bytes: 43 characters.
fn valid_s256_challenge(c: &str) -> bool {
    c.len() == 43
        && c.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Percent-encodes everything but unreserved characters (spaces as `%20`,
/// which every URI parser decodes, unlike `+`).
fn encode(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for b in v.bytes() {
        if is_unreserved(b as char) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn query(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// `uri` with `params` appended to its query.
fn with_params(uri: &str, params: &[(&str, &str)]) -> String {
    let sep = if uri.contains('?') { '&' } else { '?' };
    format!("{uri}{sep}{}", query(params))
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// One sign-in: who, which scopes, when.
#[derive(Clone, Debug)]
struct Session {
    user: User,
    scope: Vec<String>,
    auth_time: i64,
    sid: String,
}

impl Session {
    fn has(&self, scope: &str) -> bool {
        self.scope.iter().any(|s| s == scope)
    }
}

struct CodeGrant {
    session: Session,
    redirect_uri: String,
    challenge: String,
    nonce: Option<String>,
    expires: i64,
}

struct RefreshGrant {
    session: Session,
    expires: i64,
    revoked: bool,
}

/// Outstanding codes and refresh tokens.
#[derive(Default)]
pub(crate) struct Grants {
    codes: HashMap<String, CodeGrant>,
    used_codes: HashSet<String>,
    refresh: HashMap<String, RefreshGrant>,
    refresh_reuse: usize,
}

impl Issuer {
    /// A copy of the provider settings.
    pub fn settings(&self) -> Settings {
        self.inner.settings.read().unwrap().clone()
    }

    /// Changes the provider settings (takes effect on the next request).
    pub fn configure(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.inner.settings.write().unwrap());
    }

    /// Lifetime of access tokens issued from now on.
    pub fn set_access_token_ttl(&self, secs: i64) {
        self.configure(|s| s.access_token_ttl_secs = secs);
    }

    /// Signs `user` in to the "browser" (`None` signs out: the picker shows).
    pub fn log_in(&self, user: Option<User>) {
        self.configure(|s| s.logged_in = user);
    }

    /// Times a revoked (rotated or reused) refresh token was presented.
    pub fn refresh_reuse_detected(&self) -> usize {
        self.inner.grants.lock().unwrap().refresh_reuse
    }

    /// Refresh tokens that would still be accepted.
    pub fn active_refresh_tokens(&self) -> usize {
        let now = now_secs();
        self.inner
            .grants
            .lock()
            .unwrap()
            .refresh
            .values()
            .filter(|g| !g.revoked && now < g.expires)
            .count()
    }

    fn log(&self, settings: &Settings, msg: impl std::fmt::Display) {
        if settings.verbose {
            eprintln!("dev-oidc: {msg}");
        }
    }

    /// The token endpoint's success body for `session`.
    fn token_body(
        &self,
        settings: &Settings,
        session: &Session,
        nonce: Option<&str>,
        refresh_token: Option<String>,
    ) -> Value {
        let ttl = settings.access_token_ttl_secs;
        let mut spec = session.user.spec().ttl_secs(ttl);
        spec.issued_at = Some(now_secs());
        spec.auth_time = Some(session.auth_time);
        spec.sid = Some(session.sid.clone());
        spec.scope = Some(session.scope.join(" "));
        if let Some(nonce) = nonce {
            spec = spec.set("nonce", json!(nonce));
        }
        let key = self.current_key();
        let mut body = json!({
            "access_token": key.sign(&self.claims(&spec)),
            "token_type": "Bearer",
            "scope": session.scope.join(" "),
            "expires_in": ttl,
            "id_token": key.sign(&self.id_token_claims(&spec)),
        });
        if let Some(token) = refresh_token {
            body["refresh_token"] = json!(token);
        }
        body
    }

    /// Stores a new refresh token for `session` and returns it.
    fn new_refresh_token(
        &self,
        grants: &mut Grants,
        settings: &Settings,
        session: Session,
    ) -> String {
        let token = random_hex(64);
        grants.refresh.insert(
            token.clone(),
            RefreshGrant {
                session,
                expires: now_secs() + settings.refresh_token_ttl_secs,
                revoked: false,
            },
        );
        token
    }
}

fn params(raw: &[u8]) -> Vec<(String, String)> {
    form_urlencoded::parse(raw).into_owned().collect()
}

fn page(status: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title}</title><style>body{{font-family:system-ui,sans-serif;\
         max-width:30rem;margin:2rem auto;padding:0 1rem}}a.user{{display:block;\
         padding:.75rem 1rem;margin:.5rem 0;border:1px solid #888;border-radius:.5rem;\
         text-decoration:none;color:inherit}}code{{word-break:break-all}}</style></head>\
         <body><h1>{title}</h1>{body}</body></html>",
        title = escape_html(title),
    );
    (status, Html(html)).into_response()
}

/// `302 Found` (what Authentik answers; any scheme, custom ones included).
fn found(location: &str) -> Response {
    match HeaderValue::from_str(location) {
        Ok(value) => (StatusCode::FOUND, [(header::LOCATION, value)]).into_response(),
        Err(_) => page(
            StatusCode::BAD_REQUEST,
            "Invalid redirect",
            "<p>The redirect URI cannot be sent as a header.</p>",
        ),
    }
}

pub(crate) async fn authorize_get(
    State(issuer): State<Issuer>,
    RawQuery(raw): RawQuery,
) -> Response {
    issuer.authorize(params(raw.unwrap_or_default().as_bytes()))
}

pub(crate) async fn authorize_post(State(issuer): State<Issuer>, body: Bytes) -> Response {
    issuer.authorize(params(&body))
}

impl Issuer {
    fn authorize(&self, pairs: Vec<(String, String)>) -> Response {
        let settings = self.settings();
        let map: HashMap<&str, &str> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let p = |k: &str| map.get(k).copied().filter(|v| !v.is_empty());

        // Errors before the redirect URI is trusted are shown, never redirected.
        if p("client_id") != Some(self.audience()) {
            self.log(
                &settings,
                format!("authorize: unknown client_id {:?}", p("client_id")),
            );
            return page(
                StatusCode::BAD_REQUEST,
                "Unknown client",
                &format!(
                    "<p><code>client_id</code> must be <code>{}</code>.</p>",
                    escape_html(self.audience())
                ),
            );
        }
        let Some(redirect_uri) = p("redirect_uri") else {
            return page(
                StatusCode::BAD_REQUEST,
                "Missing redirect URI",
                "<p>The request has no <code>redirect_uri</code>.</p>",
            );
        };
        if !settings.allows_redirect(redirect_uri) {
            self.log(
                &settings,
                format!("authorize: redirect_uri {redirect_uri:?} not allowed"),
            );
            let allowed: String = settings
                .redirect_uris
                .iter()
                .map(|u| format!("<li><code>{}</code></li>", escape_html(u)))
                .collect();
            return page(
                StatusCode::BAD_REQUEST,
                "Redirect URI not allowed",
                &format!(
                    "<p><code>{}</code> is not registered. Allowed:</p><ul>{allowed}</ul>",
                    escape_html(redirect_uri)
                ),
            );
        }

        let state = p("state");
        let fail = |error: &str, description: &str| {
            self.log(&settings, format!("authorize: {error}: {description}"));
            let mut params = vec![("error", error), ("error_description", description)];
            if let Some(state) = state {
                params.push(("state", state));
            }
            found(&with_params(redirect_uri, &params))
        };

        if p("response_type") != Some("code") {
            return fail(
                "unsupported_response_type",
                "only response_type=code is supported",
            );
        }
        if state.is_none() {
            return fail("invalid_request", "state is required");
        }
        let Some(challenge) = p("code_challenge") else {
            return fail("invalid_request", "code_challenge is required (PKCE, S256)");
        };
        if p("code_challenge_method").unwrap_or("plain") != "S256" {
            return fail("invalid_request", "code_challenge_method must be S256");
        }
        if !valid_s256_challenge(challenge) {
            return fail(
                "invalid_request",
                "code_challenge must be BASE64URL(SHA256(verifier)): 43 characters",
            );
        }

        let requested: Vec<&str> = p("scope").unwrap_or_default().split_whitespace().collect();
        let scope: Vec<String> = SCOPES
            .iter()
            .filter(|s| requested.is_empty() || requested.contains(s))
            .map(|s| (*s).to_owned())
            .collect();

        let prompt: Vec<&str> = p("prompt").unwrap_or_default().split_whitespace().collect();
        let user = match p("login_hint") {
            Some(hint) => Some(settings.user(hint)),
            None if prompt.contains(&"login") || prompt.contains(&"select_account") => None,
            None => settings.logged_in.clone(),
        };
        let Some(user) = user else {
            if prompt.contains(&"none") {
                return fail("login_required", "nobody is signed in");
            }
            return self.picker(&settings, &pairs);
        };

        let code = random_hex(16);
        self.log(
            &settings,
            format!(
                "authorize: {} signed in, scope {:?}, code for {redirect_uri}",
                user.username,
                scope.join(" ")
            ),
        );
        let now = now_secs();
        self.inner.grants.lock().unwrap().codes.insert(
            code.clone(),
            CodeGrant {
                session: Session {
                    user,
                    scope,
                    auth_time: now,
                    sid: random_hex(32),
                },
                redirect_uri: redirect_uri.to_owned(),
                challenge: challenge.to_owned(),
                nonce: p("nonce").map(str::to_owned),
                expires: now + settings.code_ttl_secs,
            },
        );
        found(&with_params(
            redirect_uri,
            &[("code", &code), ("state", state.unwrap_or_default())],
        ))
    }

    /// A page listing the configured users (each a link that repeats the
    /// request with its `login_hint`) and a field for any other username.
    fn picker(&self, settings: &Settings, pairs: &[(String, String)]) -> Response {
        let kept: Vec<(&str, &str)> = pairs
            .iter()
            .filter(|(k, _)| k != "login_hint" && k != "prompt")
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let mut users: Vec<User> = settings.users.clone();
        users.extend(settings.logged_in.clone());
        let mut seen = HashSet::new();
        users.retain(|u| seen.insert(u.sub.clone()));
        let mut links = String::new();
        for user in &users {
            let mut params = kept.clone();
            params.push(("login_hint", &user.username));
            let _ = write!(
                links,
                "<a class=\"user\" href=\"?{}\"><strong>{}</strong><br><small>{} · sub {}</small></a>",
                escape_html(&query(&params)),
                escape_html(&user.username),
                escape_html(&user.email),
                escape_html(&user.sub),
            );
        }
        let hidden: String = kept
            .iter()
            .map(|(k, v)| {
                format!(
                    "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
                    escape_html(k),
                    escape_html(v)
                )
            })
            .collect();
        page(
            StatusCode::OK,
            &format!("Sign in to {}", self.audience()),
            &format!(
                "<p>dev-oidc test issuer: pick a user. No password.</p>{links}\
                 <form method=\"get\">{hidden}<input name=\"login_hint\" \
                 placeholder=\"any username\" required> <button>Sign in</button></form>"
            ),
        )
    }
}

/// An RFC 6749 §5.2 error.
struct TokenError {
    error: &'static str,
    description: String,
}

fn token_error(error: &'static str, description: impl Into<String>) -> TokenError {
    TokenError {
        error,
        description: description.into(),
    }
}

fn no_store(status: StatusCode, body: Value) -> Response {
    let mut resp = (status, axum::Json(body)).into_response();
    let headers = resp.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    resp
}

/// `client_id` from HTTP Basic auth, else from the form (public clients).
fn client_id(headers: &HeaderMap, form: &HashMap<String, String>) -> Option<String> {
    let basic = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|b| STANDARD.decode(b.trim()).ok())
        .and_then(|b| String::from_utf8(b).ok())
        .map(|s| s.split_once(':').map_or(s.clone(), |(id, _)| id.to_owned()));
    basic.or_else(|| form.get("client_id").cloned())
}

pub(crate) async fn token(
    State(issuer): State<Issuer>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let form: HashMap<String, String> = params(&body).into_iter().collect();
    let settings = issuer.settings();
    let grant_type = form.get("grant_type").cloned().unwrap_or_default();
    match issuer.token_request(&settings, &headers, &form) {
        Ok(body) => {
            issuer.log(&settings, format!("token: {grant_type}: ok"));
            no_store(StatusCode::OK, body)
        }
        Err(e) => {
            issuer.log(
                &settings,
                format!("token: {grant_type}: {}: {}", e.error, e.description),
            );
            no_store(
                StatusCode::BAD_REQUEST,
                json!({ "error": e.error, "error_description": e.description }),
            )
        }
    }
}

impl Issuer {
    fn token_request(
        &self,
        settings: &Settings,
        headers: &HeaderMap,
        form: &HashMap<String, String>,
    ) -> Result<Value, TokenError> {
        if client_id(headers, form).as_deref() != Some(self.audience()) {
            return Err(token_error("invalid_client", "unknown client_id"));
        }
        let f = |k: &str| form.get(k).map(String::as_str).filter(|v| !v.is_empty());
        match f("grant_type") {
            Some("authorization_code") => self.code_grant(settings, f),
            Some("refresh_token") => self.refresh_grant(settings, f),
            _ => Err(token_error(
                "unsupported_grant_type",
                "grant_type must be authorization_code or refresh_token",
            )),
        }
    }

    fn code_grant<'a>(
        &self,
        settings: &Settings,
        f: impl Fn(&str) -> Option<&'a str>,
    ) -> Result<Value, TokenError> {
        let code = f("code").ok_or_else(|| token_error("invalid_grant", "missing code"))?;
        let redirect_uri = f("redirect_uri").unwrap_or_default();
        if !settings.allows_redirect(redirect_uri) {
            return Err(token_error(
                "invalid_client",
                format!("redirect_uri {redirect_uri:?} is not registered"),
            ));
        }
        let mut grants = self.inner.grants.lock().unwrap();
        let Some(grant) = grants.codes.get(code) else {
            return Err(token_error(
                "invalid_grant",
                if grants.used_codes.contains(code) {
                    "code was already used"
                } else {
                    "unknown code"
                },
            ));
        };
        if now_secs() >= grant.expires {
            grants.codes.remove(code);
            return Err(token_error("invalid_grant", "code expired"));
        }
        if grant.redirect_uri != redirect_uri {
            return Err(token_error(
                "invalid_grant",
                "redirect_uri differs from the authorization request's",
            ));
        }
        let verifier = f("code_verifier")
            .ok_or_else(|| token_error("invalid_grant", "missing code_verifier"))?;
        if !valid_verifier(verifier) {
            return Err(token_error(
                "invalid_grant",
                "code_verifier must be 43-128 unreserved characters",
            ));
        }
        if pkce_challenge(verifier) != grant.challenge {
            return Err(token_error(
                "invalid_grant",
                "code_verifier does not match code_challenge",
            ));
        }
        let grant = grants.codes.remove(code).expect("checked above");
        grants.used_codes.insert(code.to_owned());
        let refresh = grant
            .session
            .has(OFFLINE_ACCESS)
            .then(|| self.new_refresh_token(&mut grants, settings, grant.session.clone()));
        drop(grants);
        Ok(self.token_body(settings, &grant.session, grant.nonce.as_deref(), refresh))
    }

    fn refresh_grant<'a>(
        &self,
        settings: &Settings,
        f: impl Fn(&str) -> Option<&'a str>,
    ) -> Result<Value, TokenError> {
        let token = f("refresh_token")
            .ok_or_else(|| token_error("invalid_grant", "missing refresh_token"))?;
        let mut grants = self.inner.grants.lock().unwrap();
        let now = now_secs();
        let (session, expires, revoked) = match grants.refresh.get(token) {
            None => return Err(token_error("invalid_grant", "unknown refresh_token")),
            Some(g) => (g.session.clone(), g.expires, g.revoked),
        };
        if now >= expires {
            return Err(token_error("invalid_grant", "refresh_token expired"));
        }
        if revoked {
            grants.refresh_reuse += 1;
            return Err(token_error(
                "invalid_grant",
                "refresh_token was rotated already: reuse detected",
            ));
        }
        let requested: Vec<&str> = f("scope")
            .map(|s| s.split_whitespace().collect())
            .unwrap_or_else(|| session.scope.iter().map(String::as_str).collect());
        if requested.iter().any(|s| !session.has(s)) {
            return Err(token_error("invalid_scope", "scope exceeds the grant"));
        }
        if !requested.contains(&OFFLINE_ACCESS) {
            return Err(token_error("invalid_scope", "refresh needs offline_access"));
        }
        let rotate = settings.refresh_token_threshold_secs == 0
            || expires - now < settings.refresh_token_threshold_secs;
        let refresh = rotate.then(|| {
            grants.refresh.get_mut(token).expect("present").revoked = true;
            self.new_refresh_token(&mut grants, settings, session.clone())
        });
        drop(grants);
        Ok(self.token_body(settings, &session, None, refresh))
    }
}

/// RFC 7009: forgets a refresh token (an access token is a JWT and stays
/// valid until it expires, as with Authentik's stateless verification).
/// Always `200` for this client, known token or not.
pub(crate) async fn revoke(
    State(issuer): State<Issuer>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let form: HashMap<String, String> = params(&body).into_iter().collect();
    if client_id(&headers, &form).as_deref() != Some(issuer.audience()) {
        return no_store(
            StatusCode::BAD_REQUEST,
            json!({ "error": "invalid_client", "error_description": "unknown client_id" }),
        );
    }
    if let Some(token) = form.get("token") {
        issuer.inner.grants.lock().unwrap().refresh.remove(token);
    }
    StatusCode::OK.into_response()
}

pub(crate) async fn end_session_get(
    State(issuer): State<Issuer>,
    RawQuery(raw): RawQuery,
) -> Response {
    issuer.end_session(params(raw.unwrap_or_default().as_bytes()))
}

pub(crate) async fn end_session_post(State(issuer): State<Issuer>, body: Bytes) -> Response {
    issuer.end_session(params(&body))
}

impl Issuer {
    /// A no-op logout: refresh tokens stay valid (Authentik detaches them
    /// from the browser session instead of deleting them) and the
    /// "browser" stays signed in. Redirects to an allow-listed
    /// `post_logout_redirect_uri` with `state`.
    fn end_session(&self, pairs: Vec<(String, String)>) -> Response {
        let settings = self.settings();
        let map: HashMap<String, String> = pairs.into_iter().collect();
        let p = |k: &str| map.get(k).map(String::as_str).filter(|v| !v.is_empty());
        match p("post_logout_redirect_uri") {
            None => page(
                StatusCode::OK,
                "Signed out",
                "<p>dev-oidc: nothing to do.</p>",
            ),
            Some(uri) if settings.allows_redirect(uri) => match p("state") {
                Some(state) => found(&with_params(uri, &[("state", state)])),
                None => found(uri),
            },
            Some(uri) => page(
                StatusCode::BAD_REQUEST,
                "Redirect URI not allowed",
                &format!(
                    "<p><code>{}</code> is not registered.</p>",
                    escape_html(uri)
                ),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_appendix_b() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert!(valid_verifier(verifier));
        assert!(valid_s256_challenge(&pkce_challenge(verifier)));
        let fresh = pkce_verifier();
        assert_eq!(fresh.len(), 64);
        assert!(valid_verifier(&fresh));
        assert!(!valid_verifier("short"));
        assert!(!valid_verifier(&"a".repeat(129)));
        assert!(!valid_verifier(&format!("{}+", "a".repeat(43))));
    }

    #[test]
    fn user_specs() {
        assert_eq!(User::parse("alice").unwrap(), User::new("alice"));
        assert_eq!(User::new("alice").email, "alice@example.com");
        assert_eq!(User::new("alice").sub, "alice");
        let u = User::parse("bob:bob@home.lan:8d3f").unwrap();
        assert_eq!(
            (u.username.as_str(), u.email.as_str(), u.sub.as_str()),
            ("bob", "bob@home.lan", "8d3f")
        );
        assert_eq!(User::parse("carol::c1").unwrap().email, "carol@example.com");
        assert!(User::parse("").is_err());
        assert!(User::parse(":x").is_err());
    }

    #[test]
    fn redirect_params_are_percent_encoded() {
        assert_eq!(
            with_params(
                "com.idanreed.iwilldo:/oauth2redirect",
                &[("code", "ab"), ("state", "a b+c/=")]
            ),
            "com.idanreed.iwilldo:/oauth2redirect?code=ab&state=a%20b%2Bc%2F%3D"
        );
        assert_eq!(
            with_params("http://127.0.0.1:9/cb?x=1", &[("code", "c")]),
            "http://127.0.0.1:9/cb?x=1&code=c"
        );
        assert_eq!(
            escape_html("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
    }

    #[test]
    fn redirects_are_the_list_or_the_desktop_loopback() {
        let settings = Settings::default();
        for ok in [
            DEFAULT_REDIRECT_URI,
            "http://127.0.0.1:1/callback",
            "http://127.0.0.1:43123/callback",
            "http://127.0.0.1:65535/callback",
        ] {
            assert!(settings.allows_redirect(ok), "{ok}");
        }
        for bad in [
            "com.idanreed.iwilldo:/oauth2redirect/",
            "http://127.0.0.1/callback",
            "http://127.0.0.1:/callback",
            "http://127.0.0.1:0/callback",
            "http://127.0.0.1:080/callback",
            "http://127.0.0.1:65536/callback",
            "http://127.0.0.1:8080/callback/",
            "http://127.0.0.1:8080/callback?x=1",
            "http://127.0.0.1:8080/other",
            "http://127.0.0.1:+80/callback",
            "http://localhost:8080/callback",
            "https://127.0.0.1:8080/callback",
            "http://127.0.0.1.evil.example:8080/callback",
        ] {
            assert!(!settings.allows_redirect(bad), "{bad}");
        }
        let strict = Settings {
            loopback_path: None,
            ..Settings::default()
        };
        assert!(strict.allows_redirect(DEFAULT_REDIRECT_URI));
        assert!(!strict.allows_redirect("http://127.0.0.1:8080/callback"));
    }

    #[test]
    fn login_hints_find_configured_users_by_name_or_sub() {
        let settings = Settings {
            users: vec![User::new("alice").with_sub("s-alice")],
            ..Settings::default()
        };
        assert_eq!(settings.user("alice").sub, "s-alice");
        assert_eq!(settings.user("s-alice").username, "alice");
        assert_eq!(settings.user("zed"), User::new("zed"));
    }
}
