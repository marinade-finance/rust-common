use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::response::Redirect;
use axum::routing::get;
use jsonwebtoken::Algorithm;
use jsonwebtoken::EncodingKey;
use jsonwebtoken::Header;
use jsonwebtoken::encode;
use jsonwebtoken::jwk::JwkSet;
use serde_json::Value;
use serde_json::json;
use tokio::sync::oneshot;
use tokio::sync::oneshot::error::TryRecvError;
use tokio::time::sleep;
use tokio::time::timeout;

use super::Verifier;
use super::VerifierConfig;
use super::VerifierTimings;
use crate::test_tokens::AUDIENCE;
use crate::test_tokens::JWKS_PATH;
use crate::test_tokens::KEY;
use crate::test_tokens::KID;
use crate::test_tokens::NO_JWKS;
use crate::test_tokens::OTHER_KEY;
use crate::test_tokens::WAIT;
use crate::test_tokens::WALLET;
use crate::test_tokens::claims;
use crate::test_tokens::config;
use crate::test_tokens::fast_config;
use crate::test_tokens::jwks;
use crate::test_tokens::now;
use crate::test_tokens::other_jwks;
use crate::test_tokens::ready_verifier;
use crate::test_tokens::serve;
use crate::test_tokens::sign;
use crate::test_tokens::valid_token;

/// A verifier with the keys of `jwks()` and no refresh task.
async fn verifier() -> Verifier {
    let verifier = Verifier::new(config(NO_JWKS)).unwrap();
    let jwks: JwkSet = serde_json::from_value(jwks()).unwrap();
    verifier.shared.set_keys(&jwks).await.unwrap();
    verifier
}

/// A JWK set server that counts its fetches, and answers each one after `delay` with
/// the value in `served`.
struct CountedJwks {
    url: String,
    served: Arc<Mutex<Value>>,
    fetches: Arc<AtomicUsize>,
}

impl CountedJwks {
    async fn serve(jwk_set: Value, delay: Duration) -> Self {
        let served = Arc::new(Mutex::new(jwk_set));
        let fetches = Arc::new(AtomicUsize::new(0));
        let handler = {
            let served = served.clone();
            let fetches = fetches.clone();
            move || async move {
                fetches.fetch_add(1, Ordering::SeqCst);
                sleep(delay).await;
                Json(served.lock().unwrap().clone())
            }
        };
        let url = serve(Router::new().route(JWKS_PATH, get(handler))).await;
        Self {
            url,
            served,
            fetches,
        }
    }

    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }

    /// Waits until the server got `more` fetches after this call.
    async fn wait_for_fetches(&self, more: usize) {
        let target = self.fetches() + more;
        timeout(WAIT, async {
            while self.fetches() < target {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }
}

/// A token from the auth service -> the wallet address in `sub`.
#[tokio::test]
async fn accepts_a_valid_token() {
    assert_eq!(
        verifier().await.verify(&valid_token()).await.as_deref(),
        Some(WALLET)
    );
}

/// `aud` as a list that contains this service -> accepted.
#[tokio::test]
async fn accepts_an_audience_list_with_this_service() {
    let token = sign(
        &claims(json!({ "aud": ["vault", AUDIENCE] })),
        Some(KID),
        KEY,
    );

    assert_eq!(
        verifier().await.verify(&token).await.as_deref(),
        Some(WALLET)
    );
}

/// Each failed check -> rejected.
#[tokio::test]
async fn rejects_a_token_that_fails_a_check() {
    let verifier = verifier().await;
    let cases = [
        (
            "another audience",
            sign(&claims(json!({ "aud": "vault" })), Some(KID), KEY),
        ),
        (
            "another issuer",
            sign(
                &claims(json!({ "iss": "https://evil.example" })),
                Some(KID),
                KEY,
            ),
        ),
        (
            "expired past the leeway",
            sign(&claims(json!({ "exp": now() - 120 })), Some(KID), KEY),
        ),
        (
            "no sub",
            sign(&claims(json!({ "sub": null })), Some(KID), KEY),
        ),
        (
            "no aud",
            sign(&claims(json!({ "aud": null })), Some(KID), KEY),
        ),
        (
            "no exp",
            sign(&claims(json!({ "exp": null })), Some(KID), KEY),
        ),
        (
            "another key",
            sign(&claims(json!({})), Some(KID), OTHER_KEY),
        ),
        (
            "an unknown kid",
            sign(&claims(json!({})), Some("unknown"), KEY),
        ),
        ("no kid", sign(&claims(json!({})), None, KEY)),
        ("not a JWT", "not.a.jwt".to_owned()),
    ];

    for (case, token) in cases {
        assert_eq!(verifier.verify(&token).await, None, "{case}");
    }
}

/// An HS256 token with our `kid`, keyed with the public key bytes -> rejected: only EdDSA counts.
#[tokio::test]
async fn rejects_another_algorithm() {
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some(KID.to_owned());
    let token = encode(
        &header,
        &claims(json!({})),
        &EncodingKey::from_secret(b"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo").unwrap(),
    )
    .unwrap();

    assert_eq!(verifier().await.verify(&token).await, None);
}

/// `https`, or `http` to a loopback host -> accepted.
#[test]
fn accepts_an_https_or_loopback_jwks_url() {
    let urls = [
        "https://auth.example/.well-known/jwks.json",
        "HTTPS://auth.example/.well-known/jwks.json",
        "http://localhost:3000/.well-known/jwks.json",
        "http://LOCALHOST/.well-known/jwks.json",
        "http://127.0.0.1:3000/.well-known/jwks.json",
        "http://[::1]:3000/.well-known/jwks.json",
    ];

    for url in urls {
        assert!(Verifier::new(config(url)).is_ok(), "{url}");
    }
}

/// `http` to another host, another scheme, or no URL -> an error that names the field.
#[test]
fn rejects_a_cleartext_jwks_url() {
    let not_https = "jwks_url must use https, or http to a loopback host";
    let not_a_url = "jwks_url must be a URL";
    let cases = [
        ("http://auth.example/.well-known/jwks.json", not_https),
        ("http://auth:3000/.well-known/jwks.json", not_https),
        ("http://10.0.0.1/.well-known/jwks.json", not_https),
        ("http://localhost.evil.example/jwks.json", not_https),
        ("http://127.0.0.1.evil.example/jwks.json", not_https),
        ("http://localhost@evil.example/jwks.json", not_https),
        ("http://[::1].evil.example/jwks.json", not_a_url),
        ("ftp://localhost/jwks.json", not_https),
        ("auth.example/.well-known/jwks.json", not_a_url),
        ("", not_a_url),
    ];

    for (url, message) in cases {
        let error = Verifier::new(config(url)).err().expect(url);
        assert_eq!(error.to_string(), message, "{url}");
    }
}

/// A zero timing, or a `retry` longer than `refresh_interval` -> an error that names the field.
#[test]
fn rejects_bad_timings() {
    let timings = VerifierTimings::default();
    let cases = [
        (
            Duration::ZERO,
            timings,
            "refresh_interval must be more than zero",
        ),
        (
            Duration::from_secs(300),
            VerifierTimings {
                min_refetch: Duration::ZERO,
                ..timings
            },
            "timings.min_refetch must be more than zero",
        ),
        (
            Duration::from_secs(300),
            VerifierTimings {
                fetch_timeout: Duration::ZERO,
                ..timings
            },
            "timings.fetch_timeout must be more than zero",
        ),
        (
            Duration::from_secs(300),
            VerifierTimings {
                retry: Duration::ZERO,
                ..timings
            },
            "timings.retry must be more than zero",
        ),
        (
            Duration::from_secs(4),
            timings,
            "timings.retry must not be more than refresh_interval",
        ),
    ];

    for (refresh_interval, timings, message) in cases {
        let error = Verifier::new(VerifierConfig {
            refresh_interval,
            timings,
            ..config(NO_JWKS)
        })
        .err()
        .expect(message);
        assert_eq!(error.to_string(), message);
    }
}

/// A zero leeway, or a `retry` equal to `refresh_interval` -> accepted.
#[test]
fn accepts_timings_at_their_limits() {
    let config = VerifierConfig {
        refresh_interval: Duration::from_secs(5),
        timings: VerifierTimings {
            expiry_leeway_secs: 0,
            ..VerifierTimings::default()
        },
        ..config(NO_JWKS)
    };

    assert!(Verifier::new(config).is_ok());
}

/// No keys yet -> the first token fetches the JWK set over HTTP and passes.
#[tokio::test]
async fn fetches_the_jwk_set_for_an_unknown_kid() {
    let url = serve(Router::new().route(JWKS_PATH, get(|| async { Json(jwks()) }))).await;
    let verifier = Verifier::new(config(&url)).unwrap();

    assert_eq!(
        verifier.verify(&valid_token()).await.as_deref(),
        Some(WALLET)
    );
}

/// The JWK set URL redirects to a valid JWK set -> the fetch fails.
#[tokio::test]
async fn does_not_follow_a_redirect() {
    let app = Router::new()
        .route(JWKS_PATH, get(|| async { Redirect::temporary("/moved") }))
        .route("/moved", get(|| async { Json(jwks()) }));
    let url = serve(app).await;
    let verifier = Verifier::new(config(&url)).unwrap();

    assert_eq!(verifier.verify(&valid_token()).await, None);
}

/// `spawn` -> the task fetches the JWK set, `on_ready` runs, and a token passes.
#[tokio::test]
async fn spawn_fetches_the_keys_and_runs_on_ready() {
    let (verifier, _refresh) = ready_verifier().await;

    assert_eq!(
        verifier.verify(&valid_token()).await.as_deref(),
        Some(WALLET)
    );
}

/// The issuer replaces its key -> the next refresh drops the old key, and its tokens fail.
#[tokio::test]
async fn refresh_drops_a_retired_key() {
    let served = Arc::new(Mutex::new(jwks()));
    let handler = {
        let served = served.clone();
        move || async move { Json(served.lock().unwrap().clone()) }
    };
    let url = serve(Router::new().route(JWKS_PATH, get(handler))).await;
    let (ready, is_ready) = oneshot::channel();
    let (verifier, _refresh) = Verifier::spawn(fast_config(&url), move || {
        let _ = ready.send(());
    })
    .unwrap();
    timeout(WAIT, is_ready).await.unwrap().unwrap();
    let token = valid_token();
    assert_eq!(verifier.verify(&token).await.as_deref(), Some(WALLET));

    *served.lock().unwrap() = other_jwks();

    timeout(WAIT, async {
        while verifier.verify(&token).await.is_some() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

/// A JWK set with two keys that the crate cannot use, and one good key -> the good key
/// loads.
#[tokio::test]
async fn skips_a_jwk_that_it_cannot_use() {
    let mut jwk_set = jwks();
    let keys = jwk_set["keys"].as_array_mut().unwrap();
    keys.insert(0, json!({ "kty": "PQC", "kid": "unknown-kty" }));
    keys.insert(
        0,
        json!({ "kty": "OKP", "crv": "X25519", "x": "AAAA", "kid": "x25519" }),
    );
    let url =
        serve(Router::new().route(JWKS_PATH, get(move || async move { Json(jwk_set) }))).await;
    let verifier = Verifier::new(config(&url)).unwrap();

    assert_eq!(
        verifier.verify(&valid_token()).await.as_deref(),
        Some(WALLET)
    );
}

/// The issuer serves an empty JWK set -> `on_ready` does not run. Then the issuer serves
/// a key -> `on_ready` runs.
#[tokio::test]
async fn an_empty_jwk_set_is_a_failed_fetch() {
    let issuer = CountedJwks::serve(json!({ "keys": [] }), Duration::ZERO).await;
    let (ready, mut is_ready) = oneshot::channel();
    let (verifier, _refresh) = Verifier::spawn(fast_config(&issuer.url), move || {
        let _ = ready.send(());
    })
    .unwrap();

    issuer.wait_for_fetches(2).await;
    assert_eq!(is_ready.try_recv(), Err(TryRecvError::Empty));

    *issuer.served.lock().unwrap() = jwks();
    timeout(WAIT, is_ready).await.unwrap().unwrap();
    assert_eq!(
        verifier.verify(&valid_token()).await.as_deref(),
        Some(WALLET)
    );
}

/// The issuer serves an empty JWK set after a good one -> the last keys stay.
#[tokio::test]
async fn an_empty_jwk_set_keeps_the_last_keys() {
    let issuer = CountedJwks::serve(jwks(), Duration::ZERO).await;
    let (ready, is_ready) = oneshot::channel();
    let (verifier, _refresh) = Verifier::spawn(fast_config(&issuer.url), move || {
        let _ = ready.send(());
    })
    .unwrap();
    timeout(WAIT, is_ready).await.unwrap().unwrap();

    *issuer.served.lock().unwrap() = json!({ "keys": [] });
    issuer.wait_for_fetches(2).await;

    assert_eq!(
        verifier.verify(&valid_token()).await.as_deref(),
        Some(WALLET)
    );
}

/// Two tokens with a new `kid` at the same time -> one fetch, and both pass.
#[tokio::test]
async fn tokens_with_a_new_kid_share_one_fetch() {
    let issuer = CountedJwks::serve(jwks(), Duration::from_millis(100)).await;
    let verifier = Verifier::new(config(&issuer.url)).unwrap();
    let token = valid_token();

    let (first, second) = tokio::join!(verifier.verify(&token), verifier.verify(&token));

    assert_eq!(first.as_deref(), Some(WALLET));
    assert_eq!(second.as_deref(), Some(WALLET));
    assert_eq!(issuer.fetches(), 1);
}

/// The caller that started a fetch goes away -> the fetch completes, and the next token
/// with that `kid` passes with no second fetch.
#[tokio::test]
async fn a_caller_that_goes_away_does_not_stop_the_fetch() {
    let issuer = CountedJwks::serve(jwks(), Duration::from_millis(100)).await;
    let verifier = Verifier::new(config(&issuer.url)).unwrap();
    let token = valid_token();

    let gone = timeout(Duration::from_millis(20), verifier.verify(&token)).await;
    assert!(gone.is_err());

    assert_eq!(verifier.verify(&token).await.as_deref(), Some(WALLET));
    assert_eq!(issuer.fetches(), 1);
}

/// A failed fetch for a new `kid` -> no second fetch before `min_refetch`.
#[tokio::test]
async fn a_failed_fetch_for_a_new_kid_waits_for_min_refetch() {
    let issuer = CountedJwks::serve(json!({ "keys": [] }), Duration::ZERO).await;
    let verifier = Verifier::new(config(&issuer.url)).unwrap();
    let token = valid_token();

    assert_eq!(verifier.verify(&token).await, None);
    assert_eq!(verifier.verify(&token).await, None);

    assert_eq!(issuer.fetches(), 1);
}

/// `abort` before the first poll of the refresh task -> every token fails.
#[tokio::test]
async fn refuses_every_token_after_an_abort_before_the_first_poll() {
    let url = serve(Router::new().route(JWKS_PATH, get(|| async { Json(jwks()) }))).await;
    let (verifier, refresh) = Verifier::spawn(config(&url), || ()).unwrap();

    refresh.abort();
    assert!(refresh.await.unwrap_err().is_cancelled());

    assert_eq!(verifier.verify(&valid_token()).await, None);
}

/// The refresh task ends while the verifier is alive -> every token fails.
#[tokio::test]
async fn refuses_every_token_after_the_refresh_task_stops() {
    let (verifier, refresh) = ready_verifier().await;
    let token = valid_token();
    assert_eq!(verifier.verify(&token).await.as_deref(), Some(WALLET));

    refresh.abort();
    assert!(refresh.await.unwrap_err().is_cancelled());

    assert_eq!(verifier.verify(&token).await, None);
}

/// The last verifier drops -> the refresh task ends.
#[tokio::test]
async fn refresh_task_ends_after_the_verifier_drops() {
    let (verifier, refresh) = Verifier::spawn(fast_config(NO_JWKS), || ()).unwrap();

    drop(verifier);

    timeout(WAIT, refresh).await.unwrap().unwrap();
}

/// No Tokio runtime -> an error, not a panic.
#[test]
fn spawn_needs_a_tokio_runtime() {
    let error = Verifier::spawn(config(NO_JWKS), || ()).err().unwrap();

    assert_eq!(error.to_string(), "Verifier::spawn needs a Tokio runtime");
}
