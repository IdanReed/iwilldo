//! Bearer tokens (PLAN.md §4, ADR 0003 §Server): OIDC access tokens from
//! Authentik for every route, agent tokens for MCP and the REST subset.
//!
//! **OIDC access tokens** (copied from Idid) are JWTs signed with the
//! provider's key and checked against the issuer's JWKS:
//! - only asymmetric algorithms (`RS256/384/512`, `ES256/384`) are accepted,
//!   and the token's `alg` must match the published key (no `none`, no
//!   HMAC-with-public-key confusion);
//! - `iss` must equal the configured issuer, `aud` must contain one of the
//!   accepted client ids, `exp` is required (`nbf` honoured), with a small
//!   leeway;
//! - it must be an **access token**, not the ID token Authentik issues next
//!   to it with the same key, issuer and audience: `azp` must be an accepted
//!   client id and `scope` must be present. Authentik adds both (and `uid`)
//!   only in `IDToken.to_access_token`, for every grant; its ID tokens carry
//!   none of them, and their header `typ` is `JWT` like an access token's;
//! - the JWKS is cached; an unknown `kid` triggers a refetch (at most once
//!   per cooldown, so random kids cannot hammer the IdP), and cached keys are
//!   refetched lazily after a TTL. If a refetch fails, keys already cached
//!   keep working.
//!
//! **Agent tokens** are opaque: [`new_agent_token`] mints `iwd_` + 32 random
//! bytes in base64url, and the store keeps only their SHA-256
//! ([`token_hash`]). Imported fork tokens (UUIDs) work the same way. A JWT
//! always has two dots and an agent token none, which is how
//! [`is_jwt`] tells them apart without a lookup.

use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use iwilldo_store::TokenHash;
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, RwLock};

use crate::config::OidcConfig;

/// A user authenticated by an OIDC access token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub sub: String,
    /// `preferred_username`, or `sub` when absent.
    pub username: String,
    /// `email`, or empty.
    pub email: String,
    /// `email_verified`, false when absent: an imported user binds by email
    /// only when it is true (`ServerStore::upsert_user`).
    pub email_verified: bool,
    /// `exp` (Unix seconds): `/api/v1/events` ends the stream then.
    pub expires_at: i64,
}

/// The prefix of minted agent tokens (imported fork tokens have none).
pub const AGENT_TOKEN_PREFIX: &str = "iwd_";

/// A new agent token: `iwd_` + 32 random bytes in base64url (no padding).
pub fn new_agent_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("OS randomness");
    format!("{AGENT_TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// What the store keeps of an agent token.
pub fn token_hash(token: &str) -> TokenHash {
    Sha256::digest(token.as_bytes()).into()
}

/// Whether a bearer is shaped like a JWT (`header.payload.signature`).
pub fn is_jwt(token: &str) -> bool {
    token.split('.').count() == 3
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("missing bearer token")]
    Missing,
    #[error("invalid token: {0}")]
    Invalid(String),
    /// The JWKS could not be fetched and no cached key applies; retry later.
    #[error("identity provider unavailable: {0}")]
    Unavailable(String),
}

const ACCEPTED: &[Algorithm] = &[
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::ES256,
    Algorithm::ES384,
];

#[derive(Clone)]
struct Key {
    kid: Option<String>,
    key: DecodingKey,
    /// Algorithms this key may verify (its JWK `alg`, or by key type).
    algs: Vec<Algorithm>,
}

#[derive(Default)]
struct Cache {
    keys: Vec<Key>,
    /// Last successful fetch (drives the TTL).
    fetched_at: Option<Instant>,
    /// Last fetch attempt, successful or not (drives the cooldown).
    attempted_at: Option<Instant>,
    jwks_url: Option<String>,
}

impl Cache {
    fn find(&self, kid: Option<&str>, alg: Algorithm) -> Option<Key> {
        let mut matching = self.keys.iter().filter(|k| k.algs.contains(&alg));
        match kid {
            Some(kid) => matching.find(|k| k.kid.as_deref() == Some(kid)).cloned(),
            // No kid: only unambiguous with a single candidate.
            None => {
                let first = matching.next()?;
                matching.next().is_none().then(|| first.clone())
            }
        }
    }
}

pub struct Verifier {
    config: OidcConfig,
    http: reqwest::Client,
    cache: RwLock<Cache>,
    /// Single-flight JWKS refetches.
    refresh: Mutex<()>,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: Option<bool>,
    /// The client the token was issued to. Access tokens only.
    #[serde(default)]
    azp: Option<String>,
    /// The granted scopes (a space-separated string). Access tokens only.
    #[serde(default)]
    scope: Option<Value>,
    /// Required by the validation, so always present here.
    exp: i64,
}

impl Verifier {
    pub fn new(config: OidcConfig) -> Verifier {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .user_agent(concat!("iwilldo-server/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("HTTP client");
        let jwks_url = config.jwks_url.clone();
        Verifier {
            config,
            http,
            cache: RwLock::new(Cache {
                jwks_url,
                ..Cache::default()
            }),
            refresh: Mutex::new(()),
        }
    }

    /// Validates `token` and returns the caller.
    pub async fn verify(&self, token: &str) -> Result<Identity, AuthError> {
        let header = jsonwebtoken::decode_header(token)
            .map_err(|e| AuthError::Invalid(format!("malformed token: {e}")))?;
        if !ACCEPTED.contains(&header.alg) {
            return Err(AuthError::Invalid(format!(
                "algorithm {:?} not accepted",
                header.alg
            )));
        }
        let key = self.key(header.kid.as_deref(), header.alg).await?;

        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[&self.config.issuer]);
        validation.set_audience(&self.config.audiences);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.leeway = self.config.leeway.as_secs();
        validation.validate_nbf = true;
        let claims = jsonwebtoken::decode::<Claims>(token, &key.key, &validation)
            .map_err(|e| {
                use jsonwebtoken::errors::ErrorKind;
                AuthError::Invalid(match e.kind() {
                    ErrorKind::ExpiredSignature => "token expired".into(),
                    ErrorKind::ImmatureSignature => "token not yet valid".into(),
                    ErrorKind::InvalidAudience => "wrong audience".into(),
                    ErrorKind::InvalidIssuer => "wrong issuer".into(),
                    ErrorKind::InvalidSignature => "bad signature".into(),
                    ErrorKind::MissingRequiredClaim(c) => format!("missing claim {c}"),
                    _ => e.to_string(),
                })
            })?
            .claims;
        if claims.sub.is_empty() {
            return Err(AuthError::Invalid("empty sub".into()));
        }
        // An ID token has the same signature, `iss` and `aud`, but neither
        // `azp` nor `scope` (see the module docs).
        match claims.azp.as_deref() {
            None => {
                return Err(AuthError::Invalid(
                    "not an access token (no azp: an ID token?)".into(),
                ));
            }
            Some(azp) if !self.config.audiences.iter().any(|a| a == azp) => {
                return Err(AuthError::Invalid(format!(
                    "issued to another client (azp {azp:?})"
                )));
            }
            Some(_) => {}
        }
        if claims.scope.as_ref().is_none_or(Value::is_null) {
            return Err(AuthError::Invalid(
                "not an access token (no scope: an ID token?)".into(),
            ));
        }
        let username = claims
            .preferred_username
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| claims.sub.clone());
        Ok(Identity {
            sub: claims.sub,
            username,
            email: claims.email.unwrap_or_default(),
            email_verified: claims.email_verified.unwrap_or(false),
            expires_at: claims.exp,
        })
    }

    async fn key(&self, kid: Option<&str>, alg: Algorithm) -> Result<Key, AuthError> {
        {
            let cache = self.cache.read().await;
            if !self.expired(&cache)
                && let Some(key) = cache.find(kid, alg)
            {
                return Ok(key);
            }
        }
        let _flight = self.refresh.lock().await;
        // Another request may have refreshed while we waited.
        let (fresh, cooled_down, ever_fetched, cached) = {
            let cache = self.cache.read().await;
            let cooled_down = cache
                .attempted_at
                .is_none_or(|t| t.elapsed() >= self.config.refresh_cooldown);
            (
                !self.expired(&cache),
                cooled_down,
                cache.fetched_at.is_some(),
                cache.find(kid, alg),
            )
        };
        match cached {
            // Fresh, or stale but refetched too recently: use it.
            Some(key) if fresh || !cooled_down => return Ok(key),
            None if !cooled_down => {
                return Err(if ever_fetched {
                    AuthError::Invalid("unknown signing key".into())
                } else {
                    AuthError::Unavailable("JWKS not fetched yet".into())
                });
            }
            _ => {}
        }
        let result = self.fetch().await;
        self.cache.write().await.attempted_at = Some(Instant::now());
        match result {
            Ok(()) => self
                .cache
                .read()
                .await
                .find(kid, alg)
                .ok_or_else(|| AuthError::Invalid("unknown signing key".into())),
            Err(e) => {
                tracing::warn!(error = %e, "JWKS refresh failed");
                // A stale key still verifies tokens while the IdP is down.
                cached.ok_or(AuthError::Unavailable(e))
            }
        }
    }

    fn expired(&self, cache: &Cache) -> bool {
        cache
            .fetched_at
            .is_none_or(|t| t.elapsed() >= self.config.jwks_ttl)
    }

    async fn get_json(&self, url: &str) -> Result<Value, String> {
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("GET {url}: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("GET {url}: HTTP {}", resp.status()));
        }
        resp.json().await.map_err(|e| format!("GET {url}: {e}"))
    }

    /// Refetches the key set (discovering its URL first if needed).
    async fn fetch(&self) -> Result<(), String> {
        let known = self.cache.read().await.jwks_url.clone();
        let jwks_url = match known {
            Some(url) => url,
            None => {
                let url = format!(
                    "{}/.well-known/openid-configuration",
                    self.config.issuer.trim_end_matches('/')
                );
                let doc = self.get_json(&url).await?;
                if doc["issuer"].as_str() != Some(self.config.issuer.as_str()) {
                    tracing::warn!(
                        discovered = %doc["issuer"],
                        configured = %self.config.issuer,
                        "discovery issuer differs from the configured issuer"
                    );
                }
                doc["jwks_uri"]
                    .as_str()
                    .ok_or_else(|| format!("{url}: no jwks_uri"))?
                    .to_owned()
            }
        };
        let jwks = self.get_json(&jwks_url).await?;
        let keys = parse_jwks(&jwks);
        tracing::info!(url = %jwks_url, keys = keys.len(), "fetched JWKS");
        let mut cache = self.cache.write().await;
        cache.keys = keys;
        cache.fetched_at = Some(Instant::now());
        cache.jwks_url = Some(jwks_url);
        Ok(())
    }
}

/// Signature keys from a JWKS document; anything unusable is skipped.
fn parse_jwks(doc: &Value) -> Vec<Key> {
    let Some(keys) = doc["keys"].as_array() else {
        return Vec::new();
    };
    keys.iter()
        .filter(|jwk| jwk["use"].as_str().is_none_or(|u| u == "sig"))
        .filter_map(|jwk| {
            let s = |k: &str| jwk[k].as_str();
            let (key, by_type) = match s("kty")? {
                "RSA" => (
                    DecodingKey::from_rsa_components(s("n")?, s("e")?).ok()?,
                    vec![Algorithm::RS256, Algorithm::RS384, Algorithm::RS512],
                ),
                "EC" => {
                    let alg = match s("crv")? {
                        "P-256" => Algorithm::ES256,
                        "P-384" => Algorithm::ES384,
                        _ => return None,
                    };
                    (
                        DecodingKey::from_ec_components(s("x")?, s("y")?).ok()?,
                        vec![alg],
                    )
                }
                _ => return None,
            };
            let algs = match s("alg") {
                None => by_type,
                Some(alg) => {
                    let alg: Algorithm = alg.parse().ok()?;
                    if !by_type.contains(&alg) {
                        return None;
                    }
                    vec![alg]
                }
            };
            Some(Key {
                kid: s("kid").map(str::to_owned),
                key,
                algs,
            })
        })
        .collect()
}

/// The token from an `Authorization: Bearer <token>` header value.
pub fn bearer(value: Option<&str>) -> Result<&str, AuthError> {
    let value = value.ok_or(AuthError::Missing)?;
    let (scheme, token) = value.split_once(' ').ok_or(AuthError::Missing)?;
    let token = token.trim();
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return Err(AuthError::Missing);
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agent_tokens_are_random_opaque_and_hashed() {
        let a = new_agent_token();
        let b = new_agent_token();
        assert_ne!(a, b);
        assert!(a.starts_with(AGENT_TOKEN_PREFIX));
        assert_eq!(a.len(), AGENT_TOKEN_PREFIX.len() + 43);
        assert!(!is_jwt(&a));
        assert_ne!(token_hash(&a), token_hash(&b));
        // SHA-256("abc"), as the importer hashes the fork's tokens.
        assert_eq!(
            token_hash("abc")[..4],
            [0xba, 0x78, 0x16, 0xbf],
            "plain SHA-256 of the token's bytes"
        );
        assert!(is_jwt("a.b.c"));
        assert!(!is_jwt("0192a3b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b"));
        assert!(!is_jwt("a.b"));
    }

    #[test]
    fn bearer_parsing() {
        assert_eq!(bearer(Some("Bearer abc")).unwrap(), "abc");
        assert_eq!(bearer(Some("bearer  abc ")).unwrap(), "abc");
        assert!(bearer(None).is_err());
        assert!(bearer(Some("Basic abc")).is_err());
        assert!(bearer(Some("Bearer")).is_err());
        assert!(bearer(Some("Bearer ")).is_err());
    }

    #[test]
    fn jwks_parsing_skips_unusable_keys() {
        let doc = json!({ "keys": [
            { "kty": "oct", "k": "c2VjcmV0", "kid": "hmac" },
            { "kty": "RSA", "kid": "enc", "use": "enc", "n": "AQAB", "e": "AQAB" },
            { "kty": "EC", "kid": "p521", "crv": "P-521", "x": "AA", "y": "AA" },
            { "kty": "RSA", "kid": "mismatch", "alg": "ES256", "n": "AQAB", "e": "AQAB" },
            { "kty": "RSA", "kid": "ok", "alg": "RS256", "n": "AQAB", "e": "AQAB" },
            { "kty": "RSA", "kid": "any-rs", "n": "AQAB", "e": "AQAB" },
        ]});
        let keys = parse_jwks(&doc);
        let kids: Vec<_> = keys.iter().map(|k| k.kid.clone().unwrap()).collect();
        assert_eq!(kids, ["ok", "any-rs"]);
        assert_eq!(keys[0].algs, [Algorithm::RS256]);
        assert_eq!(keys[1].algs.len(), 3);
        assert!(parse_jwks(&json!({})).is_empty());
    }

    #[test]
    fn kidless_lookup_needs_a_single_candidate() {
        let doc = json!({ "keys": [
            { "kty": "RSA", "kid": "a", "alg": "RS256", "n": "AQAB", "e": "AQAB" },
            { "kty": "RSA", "kid": "b", "alg": "RS256", "n": "AQAB", "e": "AQAB" },
        ]});
        let mut cache = Cache {
            keys: parse_jwks(&doc),
            ..Cache::default()
        };
        assert!(cache.find(None, Algorithm::RS256).is_none());
        assert!(cache.find(Some("b"), Algorithm::RS256).is_some());
        assert!(cache.find(Some("b"), Algorithm::ES256).is_none());
        cache.keys.truncate(1);
        assert!(cache.find(None, Algorithm::RS256).is_some());
    }
}
