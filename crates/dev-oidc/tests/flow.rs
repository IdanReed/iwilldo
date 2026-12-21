//! The login flows over real HTTP, as a native app drives them: an
//! in-process dev-oidc, reqwest without redirect following (the 302 to the
//! app's custom scheme is where the browser hands back to the app).

use std::collections::HashMap;

use iwilldo_dev_oidc::{
    Alg, DEFAULT_REDIRECT_URI, Issuer, Running, SigningKey, User, pkce_challenge, pkce_verifier,
    unverified_claims,
};
use reqwest::StatusCode;
use reqwest::redirect::Policy;
use serde_json::{Value, json};

const CLIENT: &str = "iwilldo";
const ALL_SCOPES: &str = "openid email profile offline_access";
const OTHER_REDIRECT: &str = "http://127.0.0.1:8123/callback";

struct Env {
    oidc: Running,
    http: reqwest::Client,
}

async fn env() -> Env {
    Env {
        oidc: iwilldo_dev_oidc::spawn(Alg::RS256).await.unwrap(),
        http: reqwest::Client::builder()
            .redirect(Policy::none())
            .build()
            .unwrap(),
    }
}

/// An AppAuth-shaped authorization request for `login_hint`.
fn request(verifier: &str, login_hint: Option<&str>) -> Vec<(&'static str, String)> {
    let mut req = vec![
        ("client_id", CLIENT.to_owned()),
        ("redirect_uri", DEFAULT_REDIRECT_URI.to_owned()),
        ("response_type", "code".to_owned()),
        ("scope", ALL_SCOPES.to_owned()),
        ("state", "st-123".to_owned()),
        ("nonce", "n-456".to_owned()),
        ("code_challenge", pkce_challenge(verifier)),
        ("code_challenge_method", "S256".to_owned()),
    ];
    if let Some(hint) = login_hint {
        req.push(("login_hint", hint.to_owned()));
    }
    req
}

/// `req` with `key` set to `value` (or removed).
fn with(
    mut req: Vec<(&'static str, String)>,
    key: &'static str,
    value: Option<&str>,
) -> Vec<(&'static str, String)> {
    req.retain(|(k, _)| *k != key);
    if let Some(v) = value {
        req.push((key, v.to_owned()));
    }
    req
}

/// The redirect target without its query, and the query.
fn location(resp: &reqwest::Response) -> (String, HashMap<String, String>) {
    assert_eq!(resp.status(), StatusCode::FOUND, "expected a redirect");
    let loc = resp.headers()["location"].to_str().unwrap();
    let url = reqwest::Url::parse(loc).unwrap();
    let params = url.query_pairs().into_owned().collect();
    let base = loc.split('?').next().unwrap().to_owned();
    (base, params)
}

impl Env {
    fn issuer(&self) -> &Issuer {
        &self.oidc.issuer
    }

    async fn authorize(&self, req: &[(&'static str, String)]) -> reqwest::Response {
        self.http
            .get(self.issuer().authorization_endpoint())
            .query(req)
            .send()
            .await
            .unwrap()
    }

    /// Signs `user` in; returns the code and its verifier.
    async fn code(&self, user: &str, scope: &str) -> (String, String) {
        let verifier = pkce_verifier();
        let req = with(request(&verifier, Some(user)), "scope", Some(scope));
        let resp = self.authorize(&req).await;
        let (base, params) = location(&resp);
        assert_eq!(base, DEFAULT_REDIRECT_URI);
        assert_eq!(params["state"], "st-123");
        (params["code"].clone(), verifier)
    }

    async fn token(&self, form: &[(&str, &str)]) -> (StatusCode, Value) {
        let resp = self
            .http
            .post(self.issuer().token_endpoint())
            .form(form)
            .send()
            .await
            .unwrap();
        let status = resp.status();
        assert_eq!(resp.headers()["cache-control"], "no-store");
        (status, resp.json().await.unwrap())
    }

    async fn exchange(&self, code: &str, verifier: &str) -> (StatusCode, Value) {
        self.token(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", DEFAULT_REDIRECT_URI),
            ("code_verifier", verifier),
            ("client_id", CLIENT),
        ])
        .await
    }

    async fn refresh(&self, refresh_token: &str) -> (StatusCode, Value) {
        self.token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", CLIENT),
        ])
        .await
    }

    /// A full sign-in with every scope; the token response.
    async fn login(&self, user: &str) -> Value {
        let (code, verifier) = self.code(user, ALL_SCOPES).await;
        let (status, body) = self.exchange(&code, &verifier).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// Verifies `token` against the published JWKS, `iss` and `aud`.
    fn verify(&self, token: &str) -> Value {
        let header = jsonwebtoken::decode_header(token).unwrap();
        let jwks: jsonwebtoken::jwk::JwkSet = serde_json::from_value(self.issuer().jwks()).unwrap();
        let jwk = jwks.find(header.kid.as_deref().unwrap()).unwrap();
        let key = jsonwebtoken::DecodingKey::from_jwk(jwk).unwrap();
        let mut validation = jsonwebtoken::Validation::new(header.alg);
        validation.set_audience(&[CLIENT]);
        validation.set_issuer(&[self.issuer().url()]);
        validation.leeway = 0;
        jsonwebtoken::decode::<Value>(token, &key, &validation)
            .unwrap()
            .claims
    }
}

/// Asserts a token-endpoint error.
fn assert_error((status, body): (StatusCode, Value), error: &str, mentions: &str) {
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], error, "{body}");
    let description = body["error_description"].as_str().unwrap();
    assert!(
        description.contains(mentions),
        "expected {mentions:?} in {description:?}"
    );
}

#[tokio::test]
async fn discovery_points_at_served_endpoints_in_authentiks_layout() {
    let env = env().await;
    let issuer = env.issuer();
    let doc: Value = env
        .http
        .get(issuer.discovery_url())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let origin = format!("http://{}", env.oidc.addr);
    assert_eq!(doc["issuer"], format!("{origin}/application/o/iwilldo/"));
    assert_eq!(
        doc["authorization_endpoint"],
        format!("{origin}/application/o/authorize/")
    );
    assert_eq!(
        doc["token_endpoint"],
        format!("{origin}/application/o/token/")
    );
    assert_eq!(
        doc["revocation_endpoint"],
        format!("{origin}/application/o/revoke/")
    );
    assert_eq!(
        doc["end_session_endpoint"],
        format!("{origin}/application/o/iwilldo/end-session/")
    );
    assert_eq!(
        doc["jwks_uri"],
        format!("{origin}/application/o/iwilldo/jwks/")
    );
    assert_eq!(doc["code_challenge_methods_supported"], json!(["S256"]));
    assert!(
        doc["scopes_supported"]
            .as_array()
            .unwrap()
            .contains(&json!("offline_access"))
    );
    assert!(
        doc["grant_types_supported"]
            .as_array()
            .unwrap()
            .contains(&json!("refresh_token"))
    );

    // Each advertised endpoint that dev-oidc implements answers.
    let get = |url: &str| env.http.get(url.to_owned()).send();
    let post = |url: &str| env.http.post(url.to_owned()).send();
    let jwks = get(doc["jwks_uri"].as_str().unwrap()).await.unwrap();
    assert_eq!(jwks.status(), StatusCode::OK);
    let authorize = get(doc["authorization_endpoint"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(authorize.status(), StatusCode::BAD_REQUEST, "no client_id");
    for endpoint in ["token_endpoint", "revocation_endpoint"] {
        let resp = post(doc[endpoint].as_str().unwrap()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{endpoint}");
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "invalid_client", "{endpoint}");
    }
    let end = get(doc["end_session_endpoint"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(end.status(), StatusCode::OK);
}

#[tokio::test]
async fn code_flow_with_pkce_issues_authentik_shaped_tokens() {
    let env = env().await;
    let verifier = pkce_verifier();
    let resp = env.authorize(&request(&verifier, Some("alice"))).await;
    let (base, params) = location(&resp);
    assert_eq!(base, DEFAULT_REDIRECT_URI, "custom scheme redirect");
    assert_eq!(params["state"], "st-123");
    let code = &params["code"];
    assert_eq!(code.len(), 32);
    assert!(code.chars().all(|c| c.is_ascii_hexdigit()));

    let (status, body) = env.exchange(code, &verifier).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 300);
    assert_eq!(body["scope"], ALL_SCOPES);
    let refresh = body["refresh_token"].as_str().unwrap();
    assert_eq!(refresh.len(), 128);

    let access = env.verify(body["access_token"].as_str().unwrap());
    assert_eq!(access["sub"], "alice");
    assert_eq!(access["preferred_username"], "alice");
    assert_eq!(access["email"], "alice@example.com");
    assert_eq!(access["aud"], CLIENT);
    assert_eq!(access["azp"], CLIENT);
    assert_eq!(access["scope"], ALL_SCOPES);
    assert_eq!(
        access["nonce"], "n-456",
        "Authentik copies the nonce here too"
    );
    assert_eq!(
        access["exp"].as_i64().unwrap() - access["iat"].as_i64().unwrap(),
        300
    );

    let id = env.verify(body["id_token"].as_str().unwrap());
    assert_eq!(id["nonce"], "n-456");
    assert_eq!(id["aud"], CLIENT);
    assert_eq!(id["sub"], "alice");
    assert_eq!(id["email"], "alice@example.com");
    for same in ["sid", "auth_time", "exp", "iss"] {
        assert_eq!(id[same], access[same], "{same}");
    }
    for extra in ["azp", "uid", "scope"] {
        assert!(id.get(extra).is_none(), "{extra} in the ID token");
    }
    let header = jsonwebtoken::decode_header(body["id_token"].as_str().unwrap()).unwrap();
    assert_eq!(
        header.kid.as_deref(),
        Some(env.issuer().current_key().kid())
    );
    assert_eq!(env.issuer().active_refresh_tokens(), 1);
}

#[tokio::test]
async fn scopes_pick_the_claims_and_offline_access_the_refresh_token() {
    let env = env().await;
    let (code, verifier) = env.code("alice", "openid email").await;
    let (status, body) = env.exchange(&code, &verifier).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"], "openid email");
    assert!(body.get("refresh_token").is_none(), "no offline_access");
    let access = env.verify(body["access_token"].as_str().unwrap());
    assert_eq!(access["email"], "alice@example.com");
    assert!(
        access.get("preferred_username").is_none(),
        "no profile scope"
    );

    // No scope means every scope; unknown scopes are dropped.
    let (code, verifier) = env.code("alice", "").await;
    assert_eq!(env.exchange(&code, &verifier).await.1["scope"], ALL_SCOPES);
    let (code, verifier) = env.code("alice", "openid groups offline_access").await;
    let body = env.exchange(&code, &verifier).await.1;
    assert_eq!(body["scope"], "openid offline_access");
    assert!(body["refresh_token"].is_string());
}

#[tokio::test]
async fn signed_in_user_or_login_hint_skip_the_page_and_the_picker_covers_nobody() {
    let env = env().await;
    let issuer = env.issuer();
    issuer.configure(|s| {
        s.users = vec![
            User::new("bob")
                .with_sub("sub-bob")
                .with_email("bob@home.lan"),
            User::new("dora"),
        ];
    });
    let verifier = pkce_verifier();

    // Nobody signed in, no hint: the picker, linking back with a hint.
    let resp = env.authorize(&request(&verifier, None)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let html = resp.text().await.unwrap();
    assert!(html.contains("Sign in to iwilldo"), "{html}");
    assert!(html.contains("login_hint=bob") && html.contains("login_hint=dora"));
    assert!(html.contains("code_challenge="), "the request is kept");

    // prompt=none cannot show it.
    let resp = env
        .authorize(&with(request(&verifier, None), "prompt", Some("none")))
        .await;
    let (_, params) = location(&resp);
    assert_eq!(params["error"], "login_required");
    assert_eq!(params["state"], "st-123");

    // A hint naming a configured user signs that user in.
    let resp = env.authorize(&request(&verifier, Some("bob"))).await;
    let code = location(&resp).1["code"].clone();
    let body = env.exchange(&code, &verifier).await.1;
    let access = env.verify(body["access_token"].as_str().unwrap());
    assert_eq!(access["sub"], "sub-bob");
    assert_eq!(access["email"], "bob@home.lan");

    // A signed-in "browser" needs no hint at all.
    issuer.log_in(Some(User::new("carol").with_email("c@x")));
    let resp = env.authorize(&request(&verifier, None)).await;
    let code = location(&resp).1["code"].clone();
    let body = env.exchange(&code, &verifier).await.1;
    let access = env.verify(body["access_token"].as_str().unwrap());
    assert_eq!(access["sub"], "carol");
    assert_eq!(access["email"], "c@x");

    // prompt=login asks again; POST works like GET.
    let resp = env
        .authorize(&with(request(&verifier, None), "prompt", Some("login")))
        .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = env
        .http
        .post(issuer.authorization_endpoint())
        .form(&request(&verifier, None))
        .send()
        .await
        .unwrap();
    assert!(location(&resp).1.contains_key("code"));
}

#[tokio::test]
async fn bad_authorization_requests_are_refused() {
    let env = env().await;
    let verifier = pkce_verifier();
    let good = || request(&verifier, Some("alice"));

    // Untrusted client or redirect: an error page, never a redirect.
    for (key, value) in [
        ("client_id", Some("other-app")),
        ("client_id", None),
        ("redirect_uri", Some("com.evil:/oauth2redirect")),
        (
            "redirect_uri",
            Some("com.idanreed.iwilldo:/oauth2redirect/"),
        ),
        ("redirect_uri", None),
    ] {
        let resp = env.authorize(&with(good(), key, value)).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{key}={value:?}");
        assert!(resp.headers().get("location").is_none());
    }

    // Everything else goes back to the app as error + state.
    let challenge = pkce_challenge(&verifier);
    for (key, value, error, mentions) in [
        (
            "response_type",
            Some("token"),
            "unsupported_response_type",
            "code",
        ),
        ("response_type", None, "unsupported_response_type", "code"),
        ("code_challenge", None, "invalid_request", "PKCE"),
        (
            "code_challenge_method",
            Some("plain"),
            "invalid_request",
            "S256",
        ),
        ("code_challenge_method", None, "invalid_request", "S256"),
        (
            "code_challenge",
            Some(&challenge[1..]),
            "invalid_request",
            "43",
        ),
    ] {
        let resp = env.authorize(&with(good(), key, value)).await;
        let (base, params) = location(&resp);
        assert_eq!(base, DEFAULT_REDIRECT_URI);
        assert_eq!(params["error"], error, "{key}={value:?}");
        assert!(params["error_description"].contains(mentions), "{params:?}");
        assert_eq!(params["state"], "st-123");
        assert!(!params.contains_key("code"));
    }
    let resp = env.authorize(&with(good(), "state", None)).await;
    let (_, params) = location(&resp);
    assert_eq!(params["error"], "invalid_request");
    assert!(params["error_description"].contains("state"));
}

#[tokio::test]
async fn wrong_verifier_or_redirect_is_rejected_and_the_code_survives_until_used() {
    let env = env().await;
    env.issuer().configure(|s| {
        s.redirect_uris.push(OTHER_REDIRECT.to_owned());
    });
    let (code, verifier) = env.code("alice", ALL_SCOPES).await;
    let exchange =
        |redirect: Option<&'static str>, verifier: Option<String>, client: &'static str| {
            let code = code.clone();
            let env = &env;
            async move {
                let mut form = vec![
                    ("grant_type", "authorization_code".to_owned()),
                    ("code", code),
                    ("client_id", client.to_owned()),
                ];
                if let Some(r) = redirect {
                    form.push(("redirect_uri", r.to_owned()));
                }
                if let Some(v) = verifier {
                    form.push(("code_verifier", v));
                }
                let form: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
                env.token(&form).await
            }
        };
    let right = Some(DEFAULT_REDIRECT_URI);

    assert_error(
        exchange(right, Some(pkce_verifier()), CLIENT).await,
        "invalid_grant",
        "does not match",
    );
    assert_error(
        exchange(right, None, CLIENT).await,
        "invalid_grant",
        "code_verifier",
    );
    assert_error(
        exchange(right, Some("too-short".into()), CLIENT).await,
        "invalid_grant",
        "43-128",
    );
    // Not registered at all: Authentik answers invalid_client.
    assert_error(
        exchange(Some("com.evil:/cb"), Some(verifier.clone()), CLIENT).await,
        "invalid_client",
        "not registered",
    );
    assert_error(
        exchange(None, Some(verifier.clone()), CLIENT).await,
        "invalid_client",
        "not registered",
    );
    // Registered, but not the one the code was issued for.
    assert_error(
        exchange(Some(OTHER_REDIRECT), Some(verifier.clone()), CLIENT).await,
        "invalid_grant",
        "redirect_uri",
    );
    assert_error(
        exchange(right, Some(verifier.clone()), "other-app").await,
        "invalid_client",
        "client_id",
    );

    // None of that consumed the code.
    let (status, body) = exchange(right, Some(verifier.clone()), CLIENT).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Single use.
    assert_error(
        exchange(right, Some(verifier.clone()), CLIENT).await,
        "invalid_grant",
        "already used",
    );
    assert_error(
        env.exchange("0".repeat(32).as_str(), &verifier).await,
        "invalid_grant",
        "unknown code",
    );
    assert_error(
        env.token(&[("grant_type", "password"), ("client_id", CLIENT)])
            .await,
        "unsupported_grant_type",
        "authorization_code",
    );
}

#[tokio::test]
async fn client_id_may_come_as_basic_auth() {
    let env = env().await;
    let (code, verifier) = env.code("alice", ALL_SCOPES).await;
    let resp = env
        .http
        .post(env.issuer().token_endpoint())
        .basic_auth(CLIENT, None::<&str>)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", DEFAULT_REDIRECT_URI),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn codes_expire() {
    let env = env().await;
    env.issuer().configure(|s| s.code_ttl_secs = 0);
    let (code, verifier) = env.code("alice", ALL_SCOPES).await;
    assert_error(
        env.exchange(&code, &verifier).await,
        "invalid_grant",
        "expired",
    );
}

#[tokio::test]
async fn refresh_rotates_and_a_reused_refresh_token_is_rejected() {
    let env = env().await;
    let issuer = env.issuer();
    let first = env.login("alice").await;
    let r1 = first["refresh_token"].as_str().unwrap();
    let a1 = env.verify(first["access_token"].as_str().unwrap());

    let (status, second) = env.refresh(r1).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    let r2 = second["refresh_token"].as_str().unwrap();
    assert_ne!(r1, r2, "rotated");
    assert_eq!(second["scope"], ALL_SCOPES);
    assert_eq!(second["expires_in"], 300);
    let a2 = env.verify(second["access_token"].as_str().unwrap());
    for same in ["sub", "sid", "auth_time", "preferred_username", "email"] {
        assert_eq!(a2[same], a1[same], "{same} kept across refresh");
    }
    assert_ne!(a2["uid"], a1["uid"]);
    let id = env.verify(second["id_token"].as_str().unwrap());
    assert!(
        id.get("nonce").is_none(),
        "no nonce on refresh (AppAuth checks)"
    );
    assert!(a2.get("nonce").is_none());
    assert_eq!(issuer.active_refresh_tokens(), 1);

    // The rotated-out token is dead, and its reuse is noticed.
    assert_error(env.refresh(r1).await, "invalid_grant", "reuse");
    assert_eq!(issuer.refresh_reuse_detected(), 1);
    // ... without revoking the newer one (Authentik does not either).
    let (status, third) = env.refresh(r2).await;
    assert_eq!(status, StatusCode::OK, "{third}");
    let r3 = third["refresh_token"].as_str().unwrap().to_owned();
    assert_error(env.refresh(r2).await, "invalid_grant", "reuse");
    assert_eq!(issuer.refresh_reuse_detected(), 2);

    // Scope: within the grant, and offline_access is required.
    let refresh_scope = |scope: &'static str| {
        let r3 = r3.clone();
        let env = &env;
        async move {
            env.token(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", r3.as_str()),
                ("client_id", CLIENT),
                ("scope", scope),
            ])
            .await
        }
    };
    assert_error(
        refresh_scope("openid offline_access admin").await,
        "invalid_scope",
        "exceeds",
    );
    assert_error(
        refresh_scope("openid profile").await,
        "invalid_scope",
        "offline_access",
    );
    // A narrower scope is accepted; the grant's scopes are kept (Authentik).
    let (status, fourth) = refresh_scope("openid offline_access").await;
    assert_eq!(status, StatusCode::OK, "{fourth}");
    assert_eq!(fourth["scope"], ALL_SCOPES);

    assert_error(env.refresh("nope").await, "invalid_grant", "unknown");
    assert_error(
        env.token(&[("grant_type", "refresh_token"), ("client_id", CLIENT)])
            .await,
        "invalid_grant",
        "missing",
    );
}

#[tokio::test]
async fn refresh_threshold_and_expiry() {
    let env = env().await;
    let issuer = env.issuer();
    // Authentik's admin-form default: renew only within an hour of expiry.
    issuer.configure(|s| s.refresh_token_threshold_secs = 3600);
    let r1 = env.login("alice").await["refresh_token"]
        .as_str()
        .unwrap()
        .to_owned();
    for _ in 0..2 {
        let (status, body) = env.refresh(&r1).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.get("refresh_token").is_none(), "not rotated: {body}");
        assert!(body["access_token"].is_string());
    }
    assert_eq!(issuer.refresh_reuse_detected(), 0);

    // A refresh token close to its end is rotated even so.
    issuer.configure(|s| s.refresh_token_ttl_secs = 60);
    let r2 = env.login("alice").await["refresh_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, body) = env.refresh(&r2).await;
    assert!(body["refresh_token"].is_string(), "{body}");

    issuer.configure(|s| s.refresh_token_ttl_secs = 0);
    let dead = env.login("alice").await["refresh_token"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_error(env.refresh(&dead).await, "invalid_grant", "expired");
}

#[tokio::test]
async fn access_token_lifetime_is_configurable() {
    let env = env().await;
    env.issuer().set_access_token_ttl(1);
    let body = env.login("alice").await;
    assert_eq!(body["expires_in"], 1);
    let claims = unverified_claims(body["access_token"].as_str().unwrap()).unwrap();
    assert_eq!(
        claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
        1
    );
    let id = unverified_claims(body["id_token"].as_str().unwrap()).unwrap();
    assert_eq!(id["exp"], claims["exp"]);
}

#[tokio::test]
async fn revocation_and_end_session() {
    let env = env().await;
    let issuer = env.issuer();
    let r1 = env.login("alice").await["refresh_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let r2 = env.login("alice").await["refresh_token"]
        .as_str()
        .unwrap()
        .to_owned();

    let revoke = |client: &'static str, token: String| {
        let env = &env;
        async move {
            env.http
                .post(env.issuer().revocation_endpoint())
                .form(&[("token", token.as_str()), ("client_id", client)])
                .send()
                .await
                .unwrap()
                .status()
        }
    };
    assert_eq!(
        revoke("other-app", r1.clone()).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(revoke(CLIENT, r1.clone()).await, StatusCode::OK);
    assert_eq!(revoke(CLIENT, "unknown".into()).await, StatusCode::OK);
    assert_error(env.refresh(&r1).await, "invalid_grant", "unknown");
    assert_eq!(
        issuer.refresh_reuse_detected(),
        0,
        "a revocation is not a reuse"
    );

    // End-session: a redirect back to the app, and nothing else.
    let end = |params: Vec<(&'static str, &'static str)>| {
        let env = &env;
        async move {
            env.http
                .get(env.issuer().end_session_endpoint())
                .query(&params)
                .send()
                .await
                .unwrap()
        }
    };
    let resp = end(vec![
        ("post_logout_redirect_uri", DEFAULT_REDIRECT_URI),
        ("state", "bye"),
        ("id_token_hint", "ignored"),
    ])
    .await;
    let (base, params) = location(&resp);
    assert_eq!(base, DEFAULT_REDIRECT_URI);
    assert_eq!(params["state"], "bye");
    let resp = end(vec![("post_logout_redirect_uri", "com.evil:/x")]).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(end(vec![]).await.status(), StatusCode::OK);
    let (status, body) = env.refresh(&r2).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "refresh tokens outlive the session: {body}"
    );
}

#[tokio::test]
async fn advertised_issuer_host_may_differ_from_the_bound_address() {
    // The emulator recipe: bound on the host's loopback, advertised as
    // 10.0.2.2 (the emulator's alias for it). Routing is by path only.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let advertised = format!("http://10.0.2.2:{port}/application/o/iwilldo/");
    let key = SigningKey::generate(Alg::ES256).unwrap();
    let oidc = iwilldo_dev_oidc::serve(listener, Issuer::new(&advertised, CLIENT, key)).unwrap();
    let env = Env {
        oidc,
        http: reqwest::Client::builder()
            .redirect(Policy::none())
            .build()
            .unwrap(),
    };
    let local = |url: &str| url.replace("10.0.2.2", "127.0.0.1");

    let doc: Value = env
        .http
        .get(local(&env.issuer().discovery_url()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(doc["issuer"], advertised);
    let authorize = doc["authorization_endpoint"].as_str().unwrap();
    assert_eq!(
        authorize,
        format!("http://10.0.2.2:{port}/application/o/authorize/")
    );

    let verifier = pkce_verifier();
    let resp = env
        .http
        .get(local(authorize))
        .query(&request(&verifier, Some("alice")))
        .send()
        .await
        .unwrap();
    let code = location(&resp).1["code"].clone();
    let resp = env
        .http
        .post(local(doc["token_endpoint"].as_str().unwrap()))
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", DEFAULT_REDIRECT_URI),
            ("code_verifier", verifier.as_str()),
            ("client_id", CLIENT),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.unwrap();
    // `iss` is what the server must be configured with (IWILLDO_OIDC_ISSUER).
    let claims = env.verify(body["access_token"].as_str().unwrap());
    assert_eq!(claims["iss"], advertised);
}

/// The desktop signs in on a loopback redirect with a port it picks at run
/// time (PLAN §4, RFC 8252 §7.3); the Authentik application allows the
/// pattern, so dev-oidc does too, on any port, at `/callback` only.
#[tokio::test]
async fn desktop_loopback_redirect_on_any_port() {
    let env = env().await;
    let redirect = "http://127.0.0.1:47231/callback";
    let verifier = pkce_verifier();
    let req = with(
        request(&verifier, Some("alice")),
        "redirect_uri",
        Some(redirect),
    );
    let resp = env.authorize(&req).await;
    let (base, params) = location(&resp);
    assert_eq!(base, redirect);
    let (status, body) = env
        .token(&[
            ("grant_type", "authorization_code"),
            ("code", params["code"].as_str()),
            ("redirect_uri", redirect),
            ("code_verifier", verifier.as_str()),
            ("client_id", CLIENT),
        ])
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let claims = env.verify(body["access_token"].as_str().unwrap());
    assert_eq!(claims["sub"], "alice");

    // Another path on loopback is not the pattern.
    let req = with(
        request(&verifier, Some("alice")),
        "redirect_uri",
        Some("http://127.0.0.1:47231/other"),
    );
    assert_eq!(env.authorize(&req).await.status(), StatusCode::BAD_REQUEST);
    // With the pattern turned off, only the list is allowed.
    env.issuer().configure(|s| s.loopback_path = None);
    let req = with(
        request(&verifier, Some("alice")),
        "redirect_uri",
        Some(redirect),
    );
    assert_eq!(env.authorize(&req).await.status(), StatusCode::BAD_REQUEST);
}
