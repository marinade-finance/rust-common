use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::routing::get;
use tower::ServiceExt;

use crate::auth::{Capability, JwtAuth, Read, Write};
use crate::auth_axum::{Auth, ProvideJwtAuth};

const SECRET: &[u8] = b"test-secret";
/// ~2096, so `exp` never passes mid-run.
const FUTURE: u64 = 4_000_000_000;
/// A well-formed JWT whose header says `alg: none`; rejected because the header
/// is not HS256, whatever the payload claims.
const ALG_NONE_TOKEN: &str = concat!(
    "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.",
    "eyJzdWIiOiJhdHRhY2tlciIsInNjb3BlIjoid3JpdGUiLCJpYXQiOjAsImV4cCI6NDAwMDAwMDAwMH0.",
);

#[derive(Clone)]
struct AppState {
    auth: Option<JwtAuth>,
}

impl ProvideJwtAuth for AppState {
    fn jwt_auth(&self) -> Option<&JwtAuth> {
        self.auth.as_ref()
    }
}

async fn read_gate(auth: Auth<Read>) -> String {
    auth.0.sub
}

async fn write_gate(auth: Auth<Write>) -> String {
    auth.0.sub
}

fn app(auth: Option<JwtAuth>) -> Router {
    Router::new()
        .route("/read", get(read_gate))
        .route("/write", get(write_gate))
        .with_state(AppState { auth })
}

fn token(scope: &str) -> String {
    JwtAuth::new(SECRET)
        .unwrap()
        .mint("ondra", scope, FUTURE, 3_600)
        .unwrap()
}

async fn call(app: Router, path: &str, bearer: Option<&str>) -> (StatusCode, String) {
    let mut request = Request::builder().uri(path);
    if let Some(token) = bearer {
        request = request.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn a_missing_token_is_401() {
    let (status, _) = call(app(Some(JwtAuth::new(SECRET).unwrap())), "/read", None).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_token_signed_with_another_secret_is_401() {
    let forged = JwtAuth::new(b"not-the-secret")
        .unwrap()
        .mint("attacker", Write::CAP, FUTURE, 3_600)
        .unwrap();

    let (status, _) = call(
        app(Some(JwtAuth::new(SECRET).unwrap())),
        "/read",
        Some(&forged),
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_expired_token_is_401() {
    let expired = JwtAuth::new(SECRET)
        .unwrap()
        .mint("ondra", Write::CAP, 1, 1)
        .unwrap();

    let (status, _) = call(
        app(Some(JwtAuth::new(SECRET).unwrap())),
        "/read",
        Some(&expired),
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_alg_none_token_is_401() {
    let (status, _) = call(
        app(Some(JwtAuth::new(SECRET).unwrap())),
        "/read",
        Some(ALG_NONE_TOKEN),
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_tampered_payload_is_401() {
    let token = token(Write::CAP);
    let parts: Vec<&str> = token.split('.').collect();
    let mut payload: Vec<char> = parts[1].chars().collect();
    let mid = payload.len() / 2;
    payload[mid] = if payload[mid] == 'A' { 'B' } else { 'A' };
    let payload: String = payload.into_iter().collect();
    let tampered = format!("{}.{}.{}", parts[0], payload, parts[2]);

    let (status, _) = call(
        app(Some(JwtAuth::new(SECRET).unwrap())),
        "/read",
        Some(&tampered),
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// The claims reach the handler, so the body is the token's `sub`.
#[tokio::test]
async fn a_read_or_write_token_passes_a_read_gate() {
    for scope in [Read::CAP, Write::CAP] {
        let (status, body) = call(
            app(Some(JwtAuth::new(SECRET).unwrap())),
            "/read",
            Some(&token(scope)),
        )
        .await;

        assert_eq!(status, StatusCode::OK, "scope {scope}");
        assert_eq!(body, "ondra", "scope {scope}");
    }
}

#[tokio::test]
async fn a_read_token_fails_a_write_gate_with_403() {
    let (status, _) = call(
        app(Some(JwtAuth::new(SECRET).unwrap())),
        "/write",
        Some(&token(Read::CAP)),
    )
    .await;

    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_write_token_passes_a_write_gate() {
    let (status, body) = call(
        app(Some(JwtAuth::new(SECRET).unwrap())),
        "/write",
        Some(&token(Write::CAP)),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "ondra");
}

/// No secret means no surface. Even a good token is answered `503`, so the gate
/// never opens on a misconfigured deployment.
#[tokio::test]
async fn no_secret_configured_is_503() {
    let (status, _) = call(app(None), "/read", Some(&token(Write::CAP))).await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}
