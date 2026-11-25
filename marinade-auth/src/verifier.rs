//! [`Verifier`] and the task that keeps its JWK set current.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::Once;
use std::sync::Weak;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use jsonwebtoken::Algorithm;
use jsonwebtoken::DecodingKey;
use jsonwebtoken::Validation;
use jsonwebtoken::decode;
use jsonwebtoken::decode_header;
use jsonwebtoken::jwk::JwkSet;
use reqwest::Url;
use reqwest::redirect::Policy;
use serde::Deserialize;
use tokio::runtime::Handle;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio::time::sleep;

/// The least time between two JWK set fetches that an unknown `kid` starts.
const MIN_REFETCH: Duration = Duration::from_secs(60);
/// Seconds of clock skew allowed on `exp`.
const LEEWAY_SECS: u64 = 60;
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
/// Time to the next fetch after a failed one.
const RETRY: Duration = Duration::from_secs(5);

/// The input of [`Verifier::spawn`].
pub struct VerifierConfig<'a> {
    /// The issuer's JWK set. Must be `https`, or `http` to a loopback host.
    pub jwks_url: &'a str,
    /// The `iss` that a token must carry.
    pub issuer: &'a str,
    /// The `aud` of a token must contain it.
    pub audience: &'a str,
    /// Time between two fetches of the JWK set. Must be more than zero.
    pub refresh_interval: Duration,
}

/// Checks access JWTs: EdDSA only, a key from the issuer's JWK set by `kid`, then `iss`,
/// `aud`, `exp` and `sub`. A clone shares the keys.
#[derive(Clone)]
pub struct Verifier {
    shared: Arc<Shared>,
}

struct Shared {
    jwks_url: Url,
    client: reqwest::Client,
    validation: Validation,
    keys: RwLock<Keys>,
    refresh_stopped: AtomicBool,
    stop_logged: Once,
}

#[derive(Default)]
struct Keys {
    by_kid: HashMap<String, DecodingKey>,
    fetched_at: Option<Instant>,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
}

impl Verifier {
    /// Checks `config`, then spawns the refresh task and returns its handle.
    ///
    /// The task fetches the JWK set at once, then every `refresh_interval`, or every 5 s
    /// after a failed fetch. Each fetch that passes replaces the keys, and a failed fetch
    /// keeps the last keys. `on_ready` runs at the first fetch that passes. Until then
    /// the verifier has no keys.
    ///
    /// The task ends within one `refresh_interval` after the last clone of the verifier
    /// drops. If the task ends in any other way, such as `abort` or a panic,
    /// [`verify`](Self::verify) refuses every token from then on.
    ///
    /// Returns an error outside a Tokio runtime.
    pub fn spawn(
        config: VerifierConfig<'_>,
        on_ready: impl FnOnce() + Send + 'static,
    ) -> Result<(Self, JoinHandle<()>)> {
        let runtime = Handle::try_current().context("Verifier::spawn needs a Tokio runtime")?;
        let refresh_interval = config.refresh_interval;
        let verifier = Self::new(config)?;
        let refresh = runtime.spawn(refresh_keys(
            Arc::downgrade(&verifier.shared),
            refresh_interval,
            on_ready,
        ));
        Ok((verifier, refresh))
    }

    fn new(config: VerifierConfig<'_>) -> Result<Self> {
        let jwks_url = Url::parse(config.jwks_url).context("jwks_url must be a URL")?;
        ensure!(
            jwks_url.scheme() == "https" || is_loopback_http(&jwks_url),
            "jwks_url must use https, or http to a loopback host"
        );
        ensure!(
            !config.refresh_interval.is_zero(),
            "refresh_interval must be more than zero"
        );
        let client = reqwest::Client::builder()
            .timeout(FETCH_TIMEOUT)
            .redirect(Policy::none())
            .build()?;
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.set_issuer(&[config.issuer]);
        validation.set_audience(&[config.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.leeway = LEEWAY_SECS;
        Ok(Self {
            shared: Arc::new(Shared {
                jwks_url,
                client,
                validation,
                keys: RwLock::default(),
                refresh_stopped: AtomicBool::new(false),
                stop_logged: Once::new(),
            }),
        })
    }

    /// The `sub` of a valid token, or `None` when any check fails.
    ///
    /// A token with an unknown `kid` fetches the JWK set again, at most once a minute.
    pub async fn verify(&self, token: &str) -> Option<String> {
        if self.shared.refresh_stopped.load(Ordering::Relaxed) {
            self.shared.stop_logged.call_once(|| {
                tracing::error!("the JWK set refresh task stopped: every token is refused");
            });
            return None;
        }
        let kid = decode_header(token).ok()?.kid?;
        let key = self.shared.key(&kid).await?;
        decode::<Claims>(token, &key, &self.shared.validation)
            .ok()
            .map(|data| data.claims.sub)
    }
}

impl Shared {
    /// Replaces the keys with the ones in `jwks` that have a `kid`.
    async fn set_keys(&self, jwks: &JwkSet) -> Result<()> {
        let mut by_kid = HashMap::new();
        for jwk in &jwks.keys {
            if let Some(kid) = &jwk.common.key_id {
                by_kid.insert(kid.clone(), DecodingKey::from_jwk(jwk)?);
            }
        }
        ensure!(!by_kid.is_empty(), "the JWK set has no key with a kid");
        *self.keys.write().await = Keys {
            by_kid,
            fetched_at: Some(Instant::now()),
        };
        Ok(())
    }

    /// Fetches the JWK set and replaces the keys.
    async fn refresh(&self) -> Result<()> {
        let jwks: JwkSet = self
            .client
            .get(self.jwks_url.clone())
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .context("the JWK set does not parse")?;
        self.set_keys(&jwks).await
    }

    /// An unknown `kid` fetches the JWK set again, at most once each `MIN_REFETCH`.
    async fn key(&self, kid: &str) -> Option<DecodingKey> {
        {
            let mut keys = self.keys.write().await;
            if let Some(key) = keys.by_kid.get(kid) {
                return Some(key.clone());
            }
            if keys.fetched_at.is_some_and(|at| at.elapsed() < MIN_REFETCH) {
                return None;
            }
            keys.fetched_at = Some(Instant::now());
        }
        if let Err(error) = self.refresh().await {
            tracing::warn!("JWK set fetch for an unknown kid failed: {error:#}");
            return None;
        }
        self.keys.read().await.by_kid.get(kid).cloned()
    }
}

/// `http` to `localhost` or a loopback IP. `host_str` gives an IPv6 host in brackets.
fn is_loopback_http(url: &Url) -> bool {
    url.scheme() == "http"
        && url.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        })
}

/// Sets `refresh_stopped` when the refresh task ends while a verifier is alive.
struct StopFlag(Weak<Shared>);

impl Drop for StopFlag {
    fn drop(&mut self) {
        if let Some(shared) = self.0.upgrade() {
            shared.refresh_stopped.store(true, Ordering::Relaxed);
        }
    }
}

async fn refresh_keys(
    verifier: Weak<Shared>,
    refresh_interval: Duration,
    on_ready: impl FnOnce() + Send,
) {
    let _stop_flag = StopFlag(verifier.clone());
    let mut on_ready = Some(on_ready);
    loop {
        let Some(shared) = verifier.upgrade() else {
            return;
        };
        let pause = match shared.refresh().await {
            Ok(()) => {
                if let Some(on_ready) = on_ready.take() {
                    on_ready();
                }
                refresh_interval
            }
            Err(error) => {
                tracing::warn!("JWK set fetch failed: {error:#}");
                RETRY.min(refresh_interval)
            }
        };
        drop(shared);
        sleep(pause).await;
    }
}

#[cfg(test)]
#[path = "verifier_test.rs"]
mod verifier_test;
