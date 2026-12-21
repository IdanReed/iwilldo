//! Authentication: OIDC access tokens through the JWKS (Idid's checks),
//! agent tokens by SHA-256, and which routes accept which.

mod common;

use std::time::Duration;

use common::{Env, env, env_with, now_secs};
use iwilldo_dev_oidc::{Alg, SigningKey, TokenSpec};
use iwilldo_server::{Accept, Caller};
use reqwest::StatusCode;
use serde_json::{Value, json};

#[tokio::test]
async fn health_needs_no_auth_and_the_healthcheck_command_agrees() {
    let env = env().await;
    let resp = env.http.get(env.url("/api/health")).send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.text().await.unwrap(), r#"{"ok":true}"#);
    let addr = env.server.addr;
    tokio::task::spawn_blocking(move || iwilldo_server::healthcheck(addr))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn healthcheck_fails_when_nothing_listens() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    assert!(
        tokio::task::spawn_blocking(move || iwilldo_server::healthcheck(addr))
            .await
            .unwrap()
            .is_err()
    );
}

#[tokio::test]
async fn a_valid_token_registers_the_user_and_later_ones_update_them() {
    let env = env().await;
    let token = env.oidc.issuer.mint(
        &TokenSpec::new("sub-alice")
            .username("alice")
            .email("alice@example.com"),
    );
    let (status, me) = env.get(&token, "/api/v1/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["username"], "alice");
    assert_eq!(me["profile"]["email"], "alice@example.com");
    let id = me["profile"]["user"].clone();

    // A renamed account is refreshed on the next request, not duplicated.
    let token = env.oidc.issuer.mint(
        &TokenSpec::new("sub-alice")
            .username("alice2")
            .email("a2@example.com"),
    );
    let (_, me) = env.get(&token, "/api/v1/me").await;
    assert_eq!(me["profile"]["user"], id);
    assert_eq!(me["username"], "alice2");
    assert_eq!(me["profile"]["email"], "a2@example.com");
}

#[tokio::test]
async fn missing_or_malformed_credentials_are_401_on_every_user_route() {
    let env = env().await;
    let routes = [
        ("POST", "/api/v1/sync"),
        ("GET", "/api/v1/events"),
        ("GET", "/api/v1/me"),
        ("PUT", "/api/v1/me/profile"),
        ("POST", "/api/v1/spaces"),
        (
            "PATCH",
            "/api/v1/spaces/0192a3b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b",
        ),
        ("GET", "/api/v1/agents"),
        ("POST", "/api/v1/agents"),
    ];
    for (method, path) in routes {
        for auth in [
            None,
            Some("Basic YTpi"),
            Some("Bearer"),
            Some("Bearer not.a.jwt"),
            Some("Bearer no-such-agent-token"),
        ] {
            let mut req = env
                .http
                .request(method.parse().unwrap(), env.url(path))
                .body("{}");
            if let Some(auth) = auth {
                req = req.header("authorization", auth);
            }
            let resp = req.send().await.unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "{method} {path} {auth:?}"
            );
            assert!(resp.headers().contains_key("www-authenticate"));
            let body: Value = resp.json().await.unwrap();
            assert_eq!(body["code"], "unauthorized");
        }
    }
}

#[tokio::test]
async fn claims_are_checked() {
    let env = env().await;
    let issuer = &env.oidc.issuer;
    env.assert_rejected(
        &issuer.mint(&TokenSpec::new("a").audience("other-app")),
        "audience",
    )
    .await;
    env.assert_rejected(
        &issuer.mint(&TokenSpec::new("a").issuer("https://evil.example/application/o/iwilldo/")),
        "issuer",
    )
    .await;
    env.assert_rejected(
        &issuer.mint(
            &TokenSpec::new("a")
                .issued_at(now_secs() - 3600)
                .ttl_secs(300),
        ),
        "expired",
    )
    .await;
    env.assert_rejected(
        &issuer.mint(&TokenSpec::new("a").set("nbf", json!(now_secs() + 3600))),
        "not yet valid",
    )
    .await;
    env.assert_rejected(&issuer.mint(&TokenSpec::new("a").remove("sub")), "sub")
        .await;
    env.assert_rejected(&issuer.mint(&TokenSpec::new("a").remove("exp")), "exp")
        .await;
    env.assert_rejected(&issuer.mint(&TokenSpec::new("")), "sub")
        .await;
    // Within the leeway an expired token still passes (clock skew).
    let token = issuer.mint(
        &TokenSpec::new("a")
            .issued_at(now_secs() - 310)
            .ttl_secs(300),
    );
    let (status, _) = env.get(&token, "/api/v1/me").await;
    assert_eq!(status, StatusCode::OK);
    // `aud` as an array containing the client id is fine.
    let token = issuer.mint(&TokenSpec::new("a").set("aud", json!(["x", "iwilldo"])));
    let (status, _) = env.get(&token, "/api/v1/me").await;
    assert_eq!(status, StatusCode::OK);
}

/// Authentik signs the ID token with the same key, `iss` and `aud` as the
/// access token; only the access token has `azp`, `uid` and `scope`.
#[tokio::test]
async fn id_tokens_are_not_bearer_tokens() {
    let env = env().await;
    let issuer = &env.oidc.issuer;
    let spec = TokenSpec::new("a").username("alice");
    let id_token = issuer.current_key().sign(&issuer.id_token_claims(&spec));
    env.assert_rejected(&id_token, "not an access token").await;
    env.assert_rejected(&issuer.mint(&spec.clone().remove("azp")), "no azp")
        .await;
    env.assert_rejected(&issuer.mint(&spec.clone().remove("scope")), "no scope")
        .await;
    env.assert_rejected(
        &issuer.mint(&spec.clone().set("scope", Value::Null)),
        "no scope",
    )
    .await;
    // Issued to another client that also lists this one in `aud`.
    env.assert_rejected(
        &issuer.mint(&spec.clone().set("azp", json!("other-app"))),
        "another client",
    )
    .await;
    // `uid` is not required, and an empty scope is still a scope.
    let (status, _) = env
        .get(&issuer.mint(&spec.clone().remove("uid")), "/api/v1/me")
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = env
        .get(&issuer.mint(&spec.clone().scope("")), "/api/v1/me")
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn several_client_ids_can_be_accepted() {
    let env = env_with(Alg::RS256, |c| {
        c.oidc.audiences = vec!["iwilldo".into(), "iwilldo-dev".into()];
    })
    .await;
    let issuer = &env.oidc.issuer;
    let dev = issuer.mint(
        &TokenSpec::new("a")
            .audience("iwilldo-dev")
            .set("azp", json!("iwilldo-dev")),
    );
    assert_eq!(env.get(&dev, "/api/v1/me").await.0, StatusCode::OK);
    env.assert_rejected(
        &issuer.mint(
            &TokenSpec::new("a")
                .audience("iwilldo-dev")
                .set("azp", json!("third")),
        ),
        "another client",
    )
    .await;
}

#[tokio::test]
async fn forged_signatures_are_401() {
    let env = env().await;
    let issuer = &env.oidc.issuer;
    let published = issuer.current_key();
    let claims = issuer.claims(&TokenSpec::new("mallory"));

    // A different key claiming the published kid.
    let forger = SigningKey::generate(Alg::RS256)
        .unwrap()
        .with_kid(published.kid());
    env.assert_rejected(&forger.sign(&claims), "signature")
        .await;

    // A valid token with its payload swapped.
    let good = issuer.token("alice");
    let other = issuer.token("mallory");
    let parts: Vec<&str> = good.split('.').collect();
    let evil: Vec<&str> = other.split('.').collect();
    let tampered = format!("{}.{}.{}", parts[0], evil[1], parts[2]);
    env.assert_rejected(&tampered, "signature").await;

    // alg=none.
    let none = iwilldo_dev_oidc::unsigned_token(
        &json!({ "alg": "none", "typ": "JWT", "kid": published.kid() }),
        &claims,
    );
    env.assert_rejected(&none, "").await;

    // HS256 keyed with the public JWK (algorithm confusion).
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256);
    header.kid = Some(published.kid().to_owned());
    let secret = published.jwk().to_string();
    let hs = jsonwebtoken::encode(
        &header,
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).unwrap(),
    )
    .unwrap();
    env.assert_rejected(&hs, "not accepted").await;

    // An ES256 token claiming the RSA key's kid.
    let es = SigningKey::generate(Alg::ES256)
        .unwrap()
        .with_kid(published.kid());
    env.assert_rejected(&es.sign(&claims), "unknown signing key")
        .await;
}

#[tokio::test]
async fn unknown_kid_triggers_a_jwks_refresh() {
    let env = env().await;
    let issuer = &env.oidc.issuer;
    assert_eq!(env.get(&issuer.token("alice"), "/api/v1/me").await.0, 200);
    assert_eq!(issuer.jwks_fetches(), 1);
    assert_eq!(
        issuer.discovery_fetches(),
        1,
        "jwks_uri came from discovery"
    );

    // Cached: no refetch for the same key.
    assert_eq!(env.get(&issuer.token("alice"), "/api/v1/me").await.0, 200);
    assert_eq!(issuer.jwks_fetches(), 1);

    // Authentik rotates its signing key: new kid, refetch, accepted.
    issuer.rotate(SigningKey::generate(Alg::RS256).unwrap());
    assert_eq!(env.get(&issuer.token("alice"), "/api/v1/me").await.0, 200);
    assert_eq!(issuer.jwks_fetches(), 2);
    assert_eq!(issuer.discovery_fetches(), 1, "jwks_uri is remembered");

    // A kid that is not published even after refetching is rejected.
    let stranger = SigningKey::generate(Alg::RS256).unwrap();
    env.assert_rejected(
        &issuer.sign_unpublished(&stranger, &TokenSpec::new("alice")),
        "unknown signing key",
    )
    .await;
    assert_eq!(issuer.jwks_fetches(), 3);
}

#[tokio::test]
async fn refetches_are_rate_limited() {
    let env = env_with(Alg::RS256, |c| {
        c.oidc.refresh_cooldown = Duration::from_secs(3600);
    })
    .await;
    let issuer = &env.oidc.issuer;
    assert_eq!(env.get(&issuer.token("alice"), "/api/v1/me").await.0, 200);
    let next = SigningKey::generate(Alg::RS256).unwrap();
    for _ in 0..5 {
        env.assert_rejected(
            &issuer.sign_unpublished(&next, &TokenSpec::new("alice")),
            "unknown signing key",
        )
        .await;
    }
    assert_eq!(
        issuer.jwks_fetches(),
        1,
        "random kids must not hammer the IdP"
    );
}

#[tokio::test]
async fn a_configured_jwks_url_skips_discovery_and_es256_works() {
    let mut jwks = None;
    let env = env_with(Alg::ES256, |c| {
        jwks = Some(format!("{}jwks/", c.oidc.issuer));
        c.oidc.jwks_url = jwks.clone();
    })
    .await;
    let issuer = &env.oidc.issuer;
    assert_eq!(env.get(&issuer.token("alice"), "/api/v1/me").await.0, 200);
    assert_eq!(issuer.discovery_fetches(), 0);
    assert_eq!(issuer.jwks_fetches(), 1);
}

#[tokio::test]
async fn an_unreachable_idp_is_503_until_keys_are_known() {
    // Nothing listens at the issuer: no keys can be fetched.
    let env = env_with(Alg::RS256, |c| {
        c.oidc.issuer = "http://127.0.0.1:9/application/o/iwilldo/".into();
    })
    .await;
    let token = env
        .oidc
        .issuer
        .mint(&TokenSpec::new("alice").issuer("http://127.0.0.1:9/application/o/iwilldo/"));
    let (status, body) = env.get(&token, "/api/v1/me").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["code"], "auth_unavailable");
}

#[tokio::test]
async fn cached_keys_survive_an_idp_outage() {
    let env = env_with(Alg::RS256, |c| {
        c.oidc.jwks_ttl = Duration::ZERO; // every request wants a refetch
    })
    .await;
    let issuer = env.oidc.issuer.clone();
    assert_eq!(env.get(&issuer.token("alice"), "/api/v1/me").await.0, 200);
    let Env {
        oidc, server, http, ..
    } = env;
    drop(oidc); // the IdP goes away
    tokio::time::sleep(Duration::from_millis(50)).await;
    let resp = http
        .get(format!("{}/api/v1/me", server.base_url()))
        .bearer_auth(issuer.token("alice"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// Agent tokens are for MCP and the REST subset only (PLAN §4): the seam
/// takes them with `Accept::UserOrAgent`, every B2 route refuses them.
#[tokio::test]
async fn agent_tokens_work_only_where_accepted_and_stop_when_revoked() {
    let env = env().await;
    let alice = env.user("alice").await;
    let (status, created) = env
        .post(&alice.token, "/api/v1/agents", json!({ "name": "Claude" }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let token = created["token"].as_str().unwrap().to_owned();
    let agent: iwilldo_domain::AgentId = created["agent"]["id"].as_str().unwrap().parse().unwrap();

    // The seam: accepted for MCP/REST, as the agent acting for alice.
    let mut headers = axum::http::HeaderMap::new();
    headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
    let caller = iwilldo_server::authenticate(env.state(), &headers, Accept::UserOrAgent)
        .await
        .unwrap();
    assert_eq!(
        caller,
        Caller::Agent {
            agent,
            user: alice.id
        }
    );
    let refused = iwilldo_server::authenticate(env.state(), &headers, Accept::UserOnly)
        .await
        .unwrap_err();
    assert_eq!(refused.status, 401);

    // Every user-only route refuses it.
    for (method, path, body) in [
        (
            "POST",
            "/api/v1/sync",
            json!({"api_version": 1, "node": 1, "spaces": []}),
        ),
        ("GET", "/api/v1/me", Value::Null),
        ("GET", "/api/v1/agents", Value::Null),
        ("POST", "/api/v1/agents", json!({ "name": "x" })),
        ("POST", "/api/v1/spaces", json!({ "name": "x" })),
        ("GET", "/api/v1/events", Value::Null),
    ] {
        let body = (!body.is_null()).then_some(body);
        let (status, answer) = env
            .request(method.parse().unwrap(), Some(&token), path, body)
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        assert!(
            answer["message"]
                .as_str()
                .unwrap()
                .contains("agent tokens are accepted only by"),
            "{answer}"
        );
    }

    // A user bearer is accepted by the seam for MCP/REST too.
    let mut user_headers = axum::http::HeaderMap::new();
    user_headers.insert(
        "authorization",
        format!("Bearer {}", alice.token).parse().unwrap(),
    );
    assert_eq!(
        iwilldo_server::authenticate(env.state(), &user_headers, Accept::UserOrAgent)
            .await
            .unwrap(),
        alice.caller()
    );

    // Revoked: the token no longer authenticates anywhere.
    let (status, _) = env
        .delete(&alice.token, &format!("/api/v1/agents/{agent}"))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let gone = iwilldo_server::authenticate(env.state(), &headers, Accept::UserOrAgent)
        .await
        .unwrap_err();
    assert_eq!(gone.status, 401);
}

#[tokio::test]
async fn unknown_routes_are_the_forks_404() {
    let env = env().await;
    for path in ["/api/v2/sync", "/api/nope", "/", "/robots.txt"] {
        let resp = env.http.get(env.url(path)).send().await.unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{path}");
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body, json!({ "error": "Not found" }));
    }
}
