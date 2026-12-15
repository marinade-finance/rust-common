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
use tokio::sync::Mutex;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio::time::sleep;
use tracing::Instrument;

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
    pub timings: VerifierTimings,
}

/// The timings of a [`Verifier`] other than `refresh_interval`.
#[derive(Debug, Clone, Copy)]
pub struct VerifierTimings {
    /// The least time between two JWK set fetches that an unknown `kid` starts. Must be
    /// more than zero.
    pub min_refetch: Duration,
    /// Seconds of clock skew allowed on `exp`.
    pub expiry_leeway_secs: u64,
    /// Must be more than zero.
    pub fetch_timeout: Duration,
    /// Time to the next fetch after a failed one. Must be more than zero and not more
    /// than `refresh_interval`.
    pub retry: Duration,
}

impl Default for VerifierTimings {
    fn default() -> Self {
        Self {
            min_refetch: Duration::from_secs(60),
            expiry_leeway_secs: 60,
            fetch_timeout: Duration::from_secs(10),
            retry: Duration::from_secs(5),
        }
    }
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
    min_refetch: Duration,
    keys: RwLock<Keys>,
    /// Held for the length of each fetch, so two fetches never race to set the keys.
    refetch: Mutex<()>,
    refresh_stopped: AtomicBool,
    stop_logged: Once,
}

#[derive(Default)]
struct Keys {
    by_kid: HashMap<String, DecodingKey>,
    /// The end of the last fetch, passed or failed.
    fetched_at: Option<Instant>,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
}

impl Verifier {
    /// Checks `config`, then spawns the refresh task and returns its handle.
    ///
    /// The task fetches the JWK set at once, then every `refresh_interval`, or every
    /// `timings.retry` after a failed fetch. Each fetch that passes replaces the keys,
    /// and a failed fetch keeps the last keys. A fetch skips a JWK that has no `kid` or
    /// that does not parse, and a JWK set with no key left is a failed fetch. `on_ready`
    /// runs at the first background fetch that passes. Until then the verifier has no keys.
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
        let retry = config.timings.retry;
        let verifier = Self::new(config)?;
        let refresh = runtime.spawn(refresh_keys(
            StopFlag(Arc::downgrade(&verifier.shared)),
            refresh_interval,
            retry,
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
        let timings = config.timings;
        ensure!(
            !timings.min_refetch.is_zero(),
            "timings.min_refetch must be more than zero"
        );
        ensure!(
            !timings.fetch_timeout.is_zero(),
            "timings.fetch_timeout must be more than zero"
        );
        ensure!(
            !timings.retry.is_zero(),
            "timings.retry must be more than zero"
        );
        ensure!(
            timings.retry <= config.refresh_interval,
            "timings.retry must not be more than refresh_interval"
        );
        let mut client = reqwest::Client::builder()
            .timeout(timings.fetch_timeout)
            .redirect(Policy::none());
        if is_loopback_http(&jwks_url) {
            // A proxy would see the JWK set in cleartext and could swap the keys.
            client = client.no_proxy();
        }
        let client = client.build()?;
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.set_issuer(&[config.issuer]);
        validation.set_audience(&[config.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.leeway = timings.expiry_leeway_secs;
        Ok(Self {
            shared: Arc::new(Shared {
                jwks_url,
                client,
                validation,
                min_refetch: timings.min_refetch,
                keys: RwLock::default(),
                refetch: Mutex::default(),
                refresh_stopped: AtomicBool::new(false),
                stop_logged: Once::new(),
            }),
        })
    }

    /// The `sub` of a valid token, or `None` when any check fails.
    ///
    /// A token with an unknown `kid` fetches the JWK set again, at most once each
    /// `timings.min_refetch`. Tokens that arrive during that fetch wait for it. The fetch
    /// runs in a task of its own, so it completes when its caller goes away.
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
    /// Replaces the keys with the ones in `jwks` that have a `kid` and that parse. An
    /// error, and no change, when no key is left.
    async fn set_keys(&self, jwks: &JwkSet) -> Result<()> {
        let mut by_kid = HashMap::new();
        for jwk in &jwks.keys {
            let Some(kid) = &jwk.common.key_id else {
                continue;
            };
            match DecodingKey::from_jwk(jwk) {
                Ok(key) => {
                    by_kid.insert(kid.clone(), key);
                }
                Err(error) => tracing::warn!("skipped the JWK with kid {kid:?}: {error}"),
            }
        }
        ensure!(
            !by_kid.is_empty(),
            "the JWK set has no key with a kid that parses"
        );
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

    /// An unknown `kid` fetches the JWK set again, at most once each `min_refetch`.
    async fn key(self: &Arc<Self>, kid: &str) -> Option<DecodingKey> {
        {
            let keys = self.keys.read().await;
            if let Some(key) = keys.by_kid.get(kid) {
                return Some(key.clone());
            }
            if keys.fetched_within(self.min_refetch) {
                return None;
            }
        }
        let shared = self.clone();
        let refetch = async move { shared.refetch().await }.in_current_span();
        tokio::spawn(refetch).await.ok()?;
        self.keys.read().await.by_kid.get(kid).cloned()
    }

    /// One fetch at a time. A caller that waited for the fetch of another caller starts
    /// no fetch of its own.
    async fn refetch(&self) {
        let _one_fetch = self.refetch.lock().await;
        if self.keys.read().await.fetched_within(self.min_refetch) {
            return;
        }
        if let Err(error) = self.refresh().await {
            tracing::warn!("JWK set fetch for an unknown kid failed: {error:#}");
            self.keys.write().await.fetched_at = Some(Instant::now());
        }
    }
}

impl Keys {
    fn fetched_within(&self, time: Duration) -> bool {
        self.fetched_at.is_some_and(|at| at.elapsed() < time)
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

/// Sets `refresh_stopped` when the refresh task ends while a verifier is alive. The task
/// owns it from `spawn` on, so an `abort` before the first poll sets the flag too.
struct StopFlag(Weak<Shared>);

impl Drop for StopFlag {
    fn drop(&mut self) {
        if let Some(shared) = self.0.upgrade() {
            shared.refresh_stopped.store(true, Ordering::Relaxed);
        }
    }
}

async fn refresh_keys(
    stop_flag: StopFlag,
    refresh_interval: Duration,
    retry: Duration,
    on_ready: impl FnOnce() + Send,
) {
    let mut on_ready = Some(on_ready);
    loop {
        let Some(shared) = stop_flag.0.upgrade() else {
            return;
        };
        let refreshed = {
            let _one_fetch = shared.refetch.lock().await;
            shared.refresh().await
        };
        let pause = match refreshed {
            Ok(()) => {
                if let Some(on_ready) = on_ready.take() {
                    on_ready();
                }
                refresh_interval
            }
            Err(error) => {
                tracing::warn!("JWK set fetch failed: {error:#}");
                retry
            }
        };
        drop(shared);
        sleep(pause).await;
    }
}

#[cfg(test)]
#[path = "verifier_test.rs"]
mod verifier_test;
