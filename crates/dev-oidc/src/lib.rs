//! A test OIDC issuer that mirrors what Authentik publishes and issues
//! (PLAN.md §4 "Hermetic tests").
//!
//! - **Layout.** Authentik's per-provider issuer is
//!   `https://<host>/application/o/<slug>/`, with discovery at
//!   `<issuer>.well-known/openid-configuration` and the key set at
//!   `<issuer>jwks/`. [`Issuer::router`] serves exactly those paths.
//! - **Keys.** Authentik signs with the provider's certificate key: `RS256`
//!   for an RSA key (its default self-signed certificate), `ES256` for a
//!   P-256 key. Both are supported; [`Alg::RS256`] is the default.
//! - **Tokens.** Access tokens carry Authentik's claims: `iss`, `sub`, `aud`
//!   (the client id, a string), `exp`, `iat`, `auth_time`, `acr`, `amr`,
//!   `sid`, the scope-mapped profile claims (`email`, `email_verified`,
//!   `name`, `given_name`, `preferred_username`, `nickname`, `groups`) and
//!   the access-token extras `azp`, `uid` and `scope`. The header carries
//!   `alg`, `kid` and `typ: JWT`.
//! - **Login.** A public client (`client_id` = [`DEFAULT_AUDIENCE`]) signs in
//!   with Authorization Code + PKCE at Authentik's shared endpoints
//!   (`/application/o/authorize/`, `/application/o/token/`,
//!   `/application/o/revoke/`) and the per-provider
//!   `<issuer>end-session/`, and refreshes with rotating refresh tokens.
//!   Sign-in is non-interactive for tests (a `login_hint`, or the
//!   [`Settings::logged_in`] user), with a plain user picker otherwise. The
//!   [`oauth`] module documents how closely this follows Authentik.
//!
//! Use it in-process ([`spawn`]) or as the `dev-oidc` binary (`serve`,
//! `mint`, `keygen`). `docs/server.md` §dev-oidc is the client's guide.

pub mod oauth;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::State;
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use getrandom::SysRng;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use oauth::{
    DEFAULT_LOOPBACK_PATH, DEFAULT_REDIRECT_URI, SCOPES, Settings, User, pkce_challenge,
    pkce_verifier,
};

/// Default application slug (the issuer path is `/application/o/<slug>/`).
pub const DEFAULT_SLUG: &str = "iwilldo";
/// Default client id, which Authentik puts in `aud` and `azp`.
pub const DEFAULT_AUDIENCE: &str = "iwilldo";
/// Authentik's default `acr` value.
pub const AUTHENTIK_ACR: &str = "goauthentik.io/providers/oauth2/default";
/// The `scope` of a minted token unless [`TokenSpec::scope`] says otherwise.
pub const DEFAULT_SCOPE: &str = "openid email profile offline_access";

/// Signing algorithm. Authentik picks it from the provider's key type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
pub enum Alg {
    /// RSA 2048 + SHA-256 (Authentik's default self-signed certificate).
    #[default]
    #[value(name = "RS256")]
    RS256,
    /// P-256 + SHA-256 (an EC certificate in Authentik).
    #[value(name = "ES256")]
    ES256,
}

impl Alg {
    fn jwt(self) -> Algorithm {
        match self {
            Alg::RS256 => Algorithm::RS256,
            Alg::ES256 => Algorithm::ES256,
        }
    }
}

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn err(e: impl std::fmt::Display) -> Error {
    Error(e.to_string())
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("OS randomness");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after 1970")
        .as_secs() as i64
}

/// A private signing key and its public JWK.
#[derive(Clone, Serialize, Deserialize)]
pub struct SigningKey {
    kid: String,
    alg: Alg,
    /// PKCS#1 DER for RSA, PKCS#8 DER for EC (what `jsonwebtoken` expects),
    /// base64 in the key file.
    #[serde(with = "b64")]
    private_der: Vec<u8>,
    /// Public JWK members (`n`/`e` or `crv`/`x`/`y`).
    public: serde_json::Map<String, Value>,
}

impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SigningKey")
            .field("kid", &self.kid)
            .field("alg", &self.alg)
            .finish_non_exhaustive()
    }
}

mod b64 {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        STANDARD.decode(s).map_err(serde::de::Error::custom)
    }
}

impl SigningKey {
    /// A fresh key pair with a random `kid` (Authentik's kids are hex too).
    pub fn generate(alg: Alg) -> Result<Self, Error> {
        let mut public = serde_json::Map::new();
        let private_der = match alg {
            Alg::RS256 => {
                use rsa::pkcs1::EncodeRsaPrivateKey;
                use rsa::traits::PublicKeyParts;
                let key = rsa::PrivateKey::new(&mut SysRng, 2048).map_err(err)?;
                public.insert("n".into(), URL_SAFE_NO_PAD.encode(key.n_bytes()).into());
                public.insert("e".into(), URL_SAFE_NO_PAD.encode(key.e_bytes()).into());
                key.to_pkcs1_der().map_err(err)?.as_bytes().to_vec()
            }
            Alg::ES256 => {
                use p256::pkcs8::EncodePrivateKey;
                use rsa::Generate;
                let key =
                    p256::ecdsa::SigningKey::try_generate_from_rng(&mut SysRng).map_err(err)?;
                let point = key.verifying_key().to_sec1_point(false);
                let (x, y) = (point.x().expect("affine"), point.y().expect("uncompressed"));
                public.insert("crv".into(), "P-256".into());
                public.insert("x".into(), URL_SAFE_NO_PAD.encode(x).into());
                public.insert("y".into(), URL_SAFE_NO_PAD.encode(y).into());
                key.to_pkcs8_der().map_err(err)?.as_bytes().to_vec()
            }
        };
        Ok(SigningKey {
            kid: random_hex(16),
            alg,
            private_der,
            public,
        })
    }

    pub fn kid(&self) -> &str {
        &self.kid
    }

    pub fn alg(&self) -> Alg {
        self.alg
    }

    /// The same key under another `kid` (tests: a foreign key claiming a
    /// published kid).
    pub fn with_kid(mut self, kid: impl Into<String>) -> Self {
        self.kid = kid.into();
        self
    }

    /// The public JWK as Authentik publishes it.
    pub fn jwk(&self) -> Value {
        let mut jwk = serde_json::Map::new();
        let (kty, alg) = match self.alg {
            Alg::RS256 => ("RSA", "RS256"),
            Alg::ES256 => ("EC", "ES256"),
        };
        jwk.insert("kty".into(), kty.into());
        jwk.insert("alg".into(), alg.into());
        jwk.insert("use".into(), "sig".into());
        jwk.insert("kid".into(), self.kid.clone().into());
        jwk.extend(self.public.clone());
        Value::Object(jwk)
    }

    /// Signs `claims` as a JWT (`alg`, `kid`, `typ: JWT` header).
    pub fn sign(&self, claims: &impl Serialize) -> String {
        let mut header = Header::new(self.alg.jwt());
        header.kid = Some(self.kid.clone());
        header.typ = Some("JWT".into());
        let key = match self.alg {
            Alg::RS256 => EncodingKey::from_rsa_der(&self.private_der),
            Alg::ES256 => EncodingKey::from_ec_der(&self.private_der),
        };
        jsonwebtoken::encode(&header, claims, &key).expect("signing with a generated key")
    }

    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let json = serde_json::to_string_pretty(self).map_err(err)?;
        std::fs::write(path, json).map_err(|e| Error(format!("{}: {e}", path.display())))
    }

    pub fn load(path: &Path) -> Result<Self, Error> {
        let json = std::fs::read(path).map_err(|e| Error(format!("{}: {e}", path.display())))?;
        serde_json::from_slice(&json).map_err(|e| Error(format!("{}: {e}", path.display())))
    }

    /// Loads `path`, or generates a key and saves it there.
    pub fn load_or_generate(path: &Path, alg: Alg) -> Result<Self, Error> {
        if path.exists() {
            Self::load(path)
        } else {
            let key = Self::generate(alg)?;
            key.save(path)?;
            Ok(key)
        }
    }
}

/// What to put in a token. Unset fields take Authentik-like defaults.
#[derive(Clone, Debug)]
pub struct TokenSpec {
    pub sub: String,
    /// `preferred_username` (and `name`, `nickname`, `given_name`); defaults to `sub`.
    pub username: Option<String>,
    pub email: Option<String>,
    /// `aud`/`azp`; defaults to the issuer's client id.
    pub audience: Option<String>,
    /// `iss`; defaults to the issuer URL.
    pub issuer: Option<String>,
    /// Lifetime from now in seconds (Authentik's default is 5 minutes).
    pub ttl_secs: i64,
    /// `iat` (and `auth_time` unless set); defaults to now.
    pub issued_at: Option<i64>,
    /// `auth_time`: when the user signed in; defaults to `iat`.
    pub auth_time: Option<i64>,
    /// `sid` (one per sign-in); defaults to a random one.
    pub sid: Option<String>,
    /// `scope`, which also picks the claims: profile claims need `profile`,
    /// `email`/`email_verified` need `email`. Defaults to [`DEFAULT_SCOPE`].
    pub scope: Option<String>,
    /// Claims to set (`Some`) or remove (`None`) after the defaults.
    pub overrides: Vec<(String, Option<Value>)>,
}

impl TokenSpec {
    pub fn new(sub: impl Into<String>) -> Self {
        TokenSpec {
            sub: sub.into(),
            username: None,
            email: None,
            audience: None,
            issuer: None,
            ttl_secs: 300,
            issued_at: None,
            auth_time: None,
            sid: None,
            scope: None,
            overrides: Vec::new(),
        }
    }

    pub fn username(mut self, v: impl Into<String>) -> Self {
        self.username = Some(v.into());
        self
    }

    pub fn email(mut self, v: impl Into<String>) -> Self {
        self.email = Some(v.into());
        self
    }

    pub fn audience(mut self, v: impl Into<String>) -> Self {
        self.audience = Some(v.into());
        self
    }

    pub fn issuer(mut self, v: impl Into<String>) -> Self {
        self.issuer = Some(v.into());
        self
    }

    pub fn ttl_secs(mut self, v: i64) -> Self {
        self.ttl_secs = v;
        self
    }

    pub fn issued_at(mut self, v: i64) -> Self {
        self.issued_at = Some(v);
        self
    }

    pub fn scope(mut self, v: impl Into<String>) -> Self {
        self.scope = Some(v.into());
        self
    }

    pub fn set(mut self, claim: impl Into<String>, v: Value) -> Self {
        self.overrides.push((claim.into(), Some(v)));
        self
    }

    pub fn remove(mut self, claim: impl Into<String>) -> Self {
        self.overrides.push((claim.into(), None));
        self
    }
}

struct Inner {
    url: String,
    audience: String,
    /// Published keys; the last one signs new tokens.
    keys: RwLock<Vec<SigningKey>>,
    jwks_fetches: AtomicUsize,
    discovery_fetches: AtomicUsize,
    settings: RwLock<Settings>,
    grants: Mutex<oauth::Grants>,
}

/// An issuer: its URL, client id and published keys. Cheap to clone.
#[derive(Clone)]
pub struct Issuer {
    inner: Arc<Inner>,
}

impl Issuer {
    /// `url` is the issuer identifier, ending in `/` like Authentik's.
    pub fn new(url: impl Into<String>, audience: impl Into<String>, key: SigningKey) -> Self {
        let mut url = url.into();
        if !url.ends_with('/') {
            url.push('/');
        }
        Issuer {
            inner: Arc::new(Inner {
                url,
                audience: audience.into(),
                keys: RwLock::new(vec![key]),
                jwks_fetches: AtomicUsize::new(0),
                discovery_fetches: AtomicUsize::new(0),
                settings: RwLock::new(Settings::default()),
                grants: Mutex::new(oauth::Grants::default()),
            }),
        }
    }

    /// The `iss` value (and discovery base), e.g.
    /// `http://127.0.0.1:1234/application/o/iwilldo/`.
    pub fn url(&self) -> &str {
        &self.inner.url
    }

    pub fn audience(&self) -> &str {
        &self.inner.audience
    }

    pub fn jwks_url(&self) -> String {
        format!("{}jwks/", self.inner.url)
    }

    pub fn discovery_url(&self) -> String {
        format!("{}.well-known/openid-configuration", self.inner.url)
    }

    /// Where Authentik's shared endpoints live: the issuer's parent,
    /// `http://host/application/o/`.
    fn shared_base(&self) -> String {
        let url = &self.inner.url;
        let path = url_path(url);
        format!("{}{}", &url[..url.len() - path.len()], parent_path(&path))
    }

    /// `/application/o/authorize/`, shared by every provider.
    pub fn authorization_endpoint(&self) -> String {
        format!("{}authorize/", self.shared_base())
    }

    /// `/application/o/token/`, shared by every provider.
    pub fn token_endpoint(&self) -> String {
        format!("{}token/", self.shared_base())
    }

    /// `/application/o/revoke/`, shared by every provider.
    pub fn revocation_endpoint(&self) -> String {
        format!("{}revoke/", self.shared_base())
    }

    /// `<issuer>end-session/`.
    pub fn end_session_endpoint(&self) -> String {
        format!("{}end-session/", self.inner.url)
    }

    /// The key that signs new tokens.
    pub fn current_key(&self) -> SigningKey {
        self.inner.keys.read().unwrap().last().unwrap().clone()
    }

    /// Publishes `key` and signs with it from now on; older keys stay
    /// published (Authentik-style rotation).
    pub fn rotate(&self, key: SigningKey) {
        self.inner.keys.write().unwrap().push(key);
    }

    /// Signs new tokens with `key` *without* publishing it (a key the
    /// relying party can only learn about by refreshing, once published).
    pub fn sign_unpublished(&self, key: &SigningKey, spec: &TokenSpec) -> String {
        key.sign(&self.claims(spec))
    }

    /// Stops publishing the key with `kid`.
    pub fn retire(&self, kid: &str) {
        self.inner.keys.write().unwrap().retain(|k| k.kid != kid);
    }

    /// Number of times the JWKS endpoint was fetched.
    pub fn jwks_fetches(&self) -> usize {
        self.inner.jwks_fetches.load(Ordering::SeqCst)
    }

    /// Number of times the discovery document was fetched.
    pub fn discovery_fetches(&self) -> usize {
        self.inner.discovery_fetches.load(Ordering::SeqCst)
    }

    pub fn jwks(&self) -> Value {
        let keys: Vec<Value> = self
            .inner
            .keys
            .read()
            .unwrap()
            .iter()
            .map(SigningKey::jwk)
            .collect();
        json!({ "keys": keys })
    }

    /// The discovery document, with Authentik's endpoint layout: the shared
    /// endpoints under `/application/o/` (the issuer's parent), the
    /// per-provider ones under the issuer. Served: authorization, token,
    /// revocation, end-session and JWKS; `userinfo` and `introspection` are
    /// advertised (as Authentik does) but not served.
    pub fn discovery(&self) -> Value {
        let url = &self.inner.url;
        let base = self.shared_base();
        let alg = match self.current_key().alg {
            Alg::RS256 => "RS256",
            Alg::ES256 => "ES256",
        };
        json!({
            "issuer": url,
            "authorization_endpoint": self.authorization_endpoint(),
            "token_endpoint": self.token_endpoint(),
            "userinfo_endpoint": format!("{base}userinfo/"),
            "end_session_endpoint": self.end_session_endpoint(),
            "introspection_endpoint": format!("{base}introspect/"),
            "revocation_endpoint": self.revocation_endpoint(),
            "jwks_uri": self.jwks_url(),
            "response_types_supported": ["code", "id_token", "id_token token", "code token", "code id_token", "code id_token token"],
            "response_modes_supported": ["query", "fragment", "form_post"],
            "grant_types_supported": ["authorization_code", "refresh_token", "implicit", "client_credentials", "password", "urn:ietf:params:oauth:grant-type:device_code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": [alg],
            "token_endpoint_auth_methods_supported": ["client_secret_post", "client_secret_basic"],
            "scopes_supported": SCOPES,
            "claims_supported": ["sub", "iss", "aud", "exp", "iat", "auth_time", "acr", "amr", "nonce", "email", "email_verified", "name", "given_name", "preferred_username", "nickname", "groups"],
            // Authentik also lists "plain"; dev-oidc insists on S256.
            "code_challenge_methods_supported": ["S256"],
        })
    }

    /// The claims of an access token for `spec` (Authentik's shape).
    pub fn claims(&self, spec: &TokenSpec) -> Value {
        let iat = spec.issued_at.unwrap_or_else(now_secs);
        let username = spec.username.clone().unwrap_or_else(|| spec.sub.clone());
        let audience = spec
            .audience
            .clone()
            .unwrap_or_else(|| self.inner.audience.clone());
        let scope = spec.scope.as_deref().unwrap_or(DEFAULT_SCOPE);
        let has = |s: &str| scope.split_whitespace().any(|x| x == s);
        let mut claims = json!({
            "iss": spec.issuer.clone().unwrap_or_else(|| self.inner.url.clone()),
            "sub": spec.sub,
            "aud": audience,
            "exp": iat + spec.ttl_secs,
            "iat": iat,
            "auth_time": spec.auth_time.unwrap_or(iat),
            "acr": AUTHENTIK_ACR,
            "amr": ["pwd"],
            "sid": spec.sid.clone().unwrap_or_else(|| random_hex(32)),
            "azp": audience,
            "uid": random_hex(20),
            "scope": scope,
        });
        let map = claims.as_object_mut().expect("object");
        // Authentik's scope mappings: `email` and `profile`.
        if has("email") {
            map.insert(
                "email".into(),
                spec.email.clone().unwrap_or_default().into(),
            );
            map.insert("email_verified".into(), true.into());
        }
        if has("profile") {
            for claim in ["name", "given_name", "preferred_username", "nickname"] {
                map.insert(claim.into(), username.clone().into());
            }
            map.insert("groups".into(), json!(["iwilldo-users"]));
        }
        for (claim, value) in &spec.overrides {
            match value {
                Some(v) => {
                    map.insert(claim.clone(), v.clone());
                }
                None => {
                    map.remove(claim);
                }
            }
        }
        claims
    }

    /// The claims of the ID token issued alongside the access token for
    /// `spec`: Authentik's ID token is the access token without the
    /// access-token extras `azp`, `uid` and `scope`.
    pub fn id_token_claims(&self, spec: &TokenSpec) -> Value {
        let mut claims = self.claims(spec);
        let map = claims.as_object_mut().expect("object");
        for extra in ["azp", "uid", "scope"] {
            map.remove(extra);
        }
        claims
    }

    /// A signed access token for `spec`, with the current key.
    pub fn mint(&self, spec: &TokenSpec) -> String {
        self.current_key().sign(&self.claims(spec))
    }

    /// A valid access token for `sub` (username = `sub`).
    pub fn token(&self, sub: &str) -> String {
        self.mint(&TokenSpec::new(sub))
    }

    /// Every route at the issuer URL's path (discovery, JWKS, end-session)
    /// and at its parent (authorize, token, revoke).
    pub fn router(&self) -> Router {
        let path = url_path(&self.inner.url);
        let base = parent_path(&path);
        Router::new()
            .route(
                &format!("{path}.well-known/openid-configuration"),
                get(|State(issuer): State<Issuer>| async move {
                    issuer
                        .inner
                        .discovery_fetches
                        .fetch_add(1, Ordering::SeqCst);
                    axum::Json(issuer.discovery())
                }),
            )
            .route(
                &format!("{path}jwks/"),
                get(|State(issuer): State<Issuer>| async move {
                    issuer.inner.jwks_fetches.fetch_add(1, Ordering::SeqCst);
                    axum::Json(issuer.jwks())
                }),
            )
            .route(
                &format!("{path}end-session/"),
                get(oauth::end_session_get).post(oauth::end_session_post),
            )
            .route(
                &format!("{base}authorize/"),
                get(oauth::authorize_get).post(oauth::authorize_post),
            )
            .route(&format!("{base}token/"), post(oauth::token))
            .route(&format!("{base}revoke/"), post(oauth::revoke))
            .with_state(self.clone())
    }
}

/// The path component of `url` (`/application/o/iwilldo/`).
fn url_path(url: &str) -> String {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    match after_scheme.find('/') {
        Some(i) => after_scheme[i..].to_owned(),
        None => "/".to_owned(),
    }
}

/// `/application/o/` for `/application/o/iwilldo/`; `/` at the top.
fn parent_path(path: &str) -> String {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some((parent, _)) => format!("{parent}/"),
        None => "/".to_owned(),
    }
}

/// The payload of a JWT, unverified (tests: inspect what a client got).
pub fn unverified_claims(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}

/// The issuer URL for a dev-oidc listening on `addr`.
pub fn issuer_url(addr: SocketAddr, slug: &str) -> String {
    format!("http://{addr}/application/o/{slug}/")
}

/// An issuer serving HTTP on a local port until dropped.
pub struct Running {
    pub issuer: Issuer,
    pub addr: SocketAddr,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Running {
    pub fn url(&self) -> &str {
        self.issuer.url()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

/// Serves `issuer` on `listener` until the returned handle is dropped.
pub fn serve(listener: tokio::net::TcpListener, issuer: Issuer) -> std::io::Result<Running> {
    let addr = listener.local_addr()?;
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = issuer.router();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
    });
    Ok(Running {
        issuer,
        addr,
        shutdown: Some(tx),
    })
}

/// A fresh issuer (new key, slug [`DEFAULT_SLUG`], client id
/// [`DEFAULT_AUDIENCE`]) on `127.0.0.1` at a free port.
pub async fn spawn(alg: Alg) -> std::io::Result<Running> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = issuer_url(listener.local_addr()?, DEFAULT_SLUG);
    let key = SigningKey::generate(alg).map_err(std::io::Error::other)?;
    serve(listener, Issuer::new(url, DEFAULT_AUDIENCE, key))
}

/// An unsigned (`alg: none`) token, for negative tests.
pub fn unsigned_token(header: &Value, claims: &Value) -> String {
    format!(
        "{}.{}.",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}

/// Standard base64 of `bytes` (handy for printing DER).
pub fn base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_paths() {
        assert_eq!(
            url_path("http://127.0.0.1:9/application/o/iwilldo/"),
            "/application/o/iwilldo/"
        );
        assert_eq!(url_path("http://h"), "/");
        assert_eq!(parent_path("/application/o/iwilldo/"), "/application/o/");
        assert_eq!(parent_path("/iwilldo/"), "/");
        assert_eq!(parent_path("/"), "/");
    }

    #[test]
    fn claims_mirror_authentik_and_overrides_apply() {
        let issuer = Issuer::new(
            "http://x/application/o/iwilldo",
            "client",
            SigningKey::generate(Alg::ES256).unwrap(),
        );
        assert_eq!(issuer.url(), "http://x/application/o/iwilldo/");
        let c = issuer.claims(
            &TokenSpec::new("s1")
                .username("alice")
                .email("a@x")
                .issued_at(1000)
                .remove("groups")
                .set("aud", json!(["client", "other"])),
        );
        assert_eq!(c["iss"], "http://x/application/o/iwilldo/");
        assert_eq!(c["sub"], "s1");
        assert_eq!(c["preferred_username"], "alice");
        assert_eq!(c["email"], "a@x");
        assert_eq!(c["azp"], "client");
        assert_eq!(c["exp"], 1300);
        assert_eq!(c["acr"], AUTHENTIK_ACR);
        assert!(c.get("groups").is_none());
        assert_eq!(c["aud"], json!(["client", "other"]));
        let d = issuer.discovery();
        assert_eq!(d["jwks_uri"], "http://x/application/o/iwilldo/jwks/");
        assert_eq!(d["token_endpoint"], "http://x/application/o/token/");
        assert_eq!(
            d["authorization_endpoint"],
            "http://x/application/o/authorize/"
        );
        assert_eq!(d["revocation_endpoint"], "http://x/application/o/revoke/");
        assert_eq!(
            d["end_session_endpoint"],
            "http://x/application/o/iwilldo/end-session/"
        );
        assert_eq!(d["code_challenge_methods_supported"], json!(["S256"]));
        let top = Issuer::new("http://h:1/", "c", issuer.current_key());
        assert_eq!(top.token_endpoint(), "http://h:1/token/");
    }

    #[test]
    fn scope_picks_the_claims_and_the_id_token_drops_the_extras() {
        let issuer = Issuer::new(
            "http://x/application/o/iwilldo/",
            "client",
            SigningKey::generate(Alg::ES256).unwrap(),
        );
        let spec = TokenSpec::new("s1").username("alice").email("a@x");
        let all = issuer.claims(&spec);
        assert_eq!(all["scope"], DEFAULT_SCOPE);
        assert_eq!(all["email"], "a@x");
        assert_eq!(all["groups"], json!(["iwilldo-users"]));

        let bare = issuer.claims(&spec.clone().scope("openid offline_access"));
        for claim in [
            "email",
            "email_verified",
            "preferred_username",
            "name",
            "groups",
        ] {
            assert!(bare.get(claim).is_none(), "{claim} without its scope");
        }
        let email_only = issuer.claims(&spec.clone().scope("openid email"));
        assert_eq!(email_only["email"], "a@x");
        assert!(email_only.get("preferred_username").is_none());

        let mut session = spec.clone();
        session.auth_time = Some(5);
        session.sid = Some("sid-1".into());
        let id = issuer.id_token_claims(&session.clone().set("nonce", json!("n")));
        assert_eq!(id["auth_time"], 5);
        assert_eq!(id["sid"], "sid-1");
        assert_eq!(id["nonce"], "n");
        assert_eq!(id["aud"], "client");
        assert_eq!(id["preferred_username"], "alice");
        for extra in ["azp", "uid", "scope"] {
            assert!(id.get(extra).is_none(), "{extra} in the ID token");
        }
        assert_eq!(
            unverified_claims(&issuer.mint(&session)).unwrap()["sid"],
            "sid-1"
        );
        assert!(unverified_claims("not-a-jwt").is_none());
    }

    #[test]
    fn tokens_verify_against_the_published_jwk() {
        for alg in [Alg::RS256, Alg::ES256] {
            let started = std::time::Instant::now();
            let issuer = Issuer::new(
                "http://x/application/o/h/",
                "c",
                SigningKey::generate(alg).unwrap(),
            );
            eprintln!("{alg:?} keygen: {:?}", started.elapsed());
            let token = issuer.mint(&TokenSpec::new("s").username("u"));
            let header = jsonwebtoken::decode_header(&token).unwrap();
            assert_eq!(header.kid.as_deref(), Some(issuer.current_key().kid()));
            assert_eq!(header.typ.as_deref(), Some("JWT"));
            let jwks: jsonwebtoken::jwk::JwkSet = serde_json::from_value(issuer.jwks()).unwrap();
            let key = jsonwebtoken::DecodingKey::from_jwk(&jwks.keys[0]).unwrap();
            let mut validation = jsonwebtoken::Validation::new(alg.jwt());
            validation.set_audience(&["c"]);
            validation.set_issuer(&["http://x/application/o/h/"]);
            let data = jsonwebtoken::decode::<Value>(&token, &key, &validation).unwrap();
            assert_eq!(data.claims["preferred_username"], "u");
        }
    }

    #[test]
    fn key_file_round_trip() {
        let dir = std::env::temp_dir().join(format!("dev-oidc-{}", random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("key.json");
        let a = SigningKey::load_or_generate(&path, Alg::ES256).unwrap();
        let b = SigningKey::load_or_generate(&path, Alg::RS256).unwrap();
        assert_eq!(a.kid(), b.kid());
        assert_eq!(a.jwk(), b.jwk());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
