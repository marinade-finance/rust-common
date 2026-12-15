//! Keys, tokens and a JWK set server that the tests share.

use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use axum::Json;
use axum::Router;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jsonwebtoken::Algorithm;
use jsonwebtoken::EncodingKey;
use jsonwebtoken::Header;
use jsonwebtoken::encode;
use serde_json::Value;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::verifier::Verifier;
use crate::verifier::VerifierConfig;
use crate::verifier::VerifierTimings;

/// RFC 8037, appendix A.1, as base64 PKCS#8 v1 DER.
pub const KEY: &str = "MC4CAQAwBQYDK2VwBCIEIJ1hsZ3v/VpguoRK9JLsLMREScVpezJpGXA7rAMcrn9g";
/// The RFC 7638 thumbprint of `KEY`, as the auth service computes it.
pub const KID: &str = "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k";
pub const OTHER_KEY: &str = "MC4CAQAwBQYDK2VwBCIEILoUUdQ8lfCbI3iJEIlDkuWSKzdL2tzbXkIjIYOHmH5w";
pub const OTHER_KID: &str = "other";
pub const ISSUER: &str = "https://auth.example";
pub const AUDIENCE: &str = "urn:marinade:address-book";
pub const WALLET: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
pub const JWKS_PATH: &str = "/.well-known/jwks.json";
/// Nothing listens here, so a JWK set fetch fails at once.
pub const NO_JWKS: &str = "http://127.0.0.1:9/.well-known/jwks.json";
/// The longest time a test waits for the refresh task.
pub const WAIT: Duration = Duration::from_secs(5);

/// The JWK set with the public key of `KEY`.
pub fn jwks() -> Value {
    jwk_set("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo", KID)
}

/// The JWK set with the public key of `OTHER_KEY`.
pub fn other_jwks() -> Value {
    jwk_set("vJwI0y24hJVLGe8KTxXbJM6iZ0vhQkrfdhvI-u61a20", OTHER_KID)
}

fn jwk_set(x: &str, kid: &str) -> Value {
    json!({ "keys": [{
        "kty": "OKP",
        "crv": "Ed25519",
        "x": x,
        "kid": kid,
        "alg": "EdDSA",
        "use": "sig",
    }]})
}

pub fn config(jwks_url: &str) -> VerifierConfig<'_> {
    VerifierConfig {
        jwks_url,
        issuer: ISSUER,
        audience: AUDIENCE,
        refresh_interval: Duration::from_secs(300),
        timings: VerifierTimings::default(),
    }
}

/// `config`, with a fetch every 20 ms, after a failed fetch too.
pub fn fast_config(jwks_url: &str) -> VerifierConfig<'_> {
    VerifierConfig {
        refresh_interval: Duration::from_millis(20),
        timings: VerifierTimings {
            retry: Duration::from_millis(20),
            ..VerifierTimings::default()
        },
        ..config(jwks_url)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Claims the auth service issues for `WALLET`, with `changes` merged over them.
pub fn claims(changes: Value) -> Value {
    let mut claims = json!({
        "iss": ISSUER,
        "sub": WALLET,
        "aud": AUDIENCE,
        "iat": now(),
        "exp": now() + 300,
        "jti": "a1",
    });
    for (name, value) in changes.as_object().unwrap() {
        if value.is_null() {
            claims.as_object_mut().unwrap().remove(name);
        } else {
            claims[name] = value.clone();
        }
    }
    claims
}

pub fn sign(claims: &Value, kid: Option<&str>, key: &str) -> String {
    let mut header = Header::new(Algorithm::EdDSA);
    header.kid = kid.map(str::to_owned);
    encode(
        &header,
        claims,
        &EncodingKey::from_ed_der(&STANDARD.decode(key).unwrap()),
    )
    .unwrap()
}

/// A token from the auth service for `WALLET`.
pub fn valid_token() -> String {
    sign(&claims(json!({})), Some(KID), KEY)
}

/// Serves `app` on a loopback port and gives the URL of `JWKS_PATH` there.
pub async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}{JWKS_PATH}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// A spawned verifier, after its first fetch of `jwks()` from a loopback server.
pub async fn ready_verifier() -> (Verifier, JoinHandle<()>) {
    let url = serve(Router::new().route(JWKS_PATH, get(|| async { Json(jwks()) }))).await;
    let (ready, is_ready) = oneshot::channel();
    let spawned = Verifier::spawn(config(&url), move || {
        let _ = ready.send(());
    })
    .unwrap();
    timeout(WAIT, is_ready).await.unwrap().unwrap();
    spawned
}
