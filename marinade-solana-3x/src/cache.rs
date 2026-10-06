//! A read-through TTL cache over one [`RpcClient`], for the reads a service
//! makes on every request and whose answer is the same for every caller.
//!
//! The split is what makes it work. Accounts and the epoch do not depend on the
//! request, so every concurrent caller shares one read per TTL, while
//! [`RpcCache::rpc`] stays reachable for the reads that have to stay
//! per-request.
//!
//! The blockhash is deliberately not here. A held blockhash is an older
//! blockhash, and a transaction built on one pays for that age out of the 150
//! blocks it stays valid for. A TTL picked for account reads is not a TTL
//! anyone chose for that. Read it with
//! `RpcCache::rpc().get_latest_blockhash()`.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use solana_account::Account;
use solana_epoch_info::EpochInfo;
use solana_pubkey::Pubkey;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use solana_rpc_client_api::client_error;
use tracing::Instrument;

/// Enough for a service's fixed set of keys and then some. This is a bound
/// rather than a target: an entry is keyed by exactly what was asked for, so a
/// caller that varies its requests would otherwise grow the cache forever.
///
/// It counts entries, not bytes. One entry is a whole `getMultipleAccounts`
/// answer, so the memory this bound allows is the widest batch the caller asks
/// for, times this.
const MAX_ENTRIES: u64 = 1024;

/// moka's builder panics on a time-to-live past a thousand years, so a caller
/// spelling "hold it forever" as [`Duration::MAX`] would take the process down
/// inside [`RpcCache::new`]. A thousand years is exactly what that caller
/// meant, so the TTL saturates here instead of reaching the assertion.
const MAX_TTL: Duration = Duration::from_secs(1_000 * 365 * 24 * 60 * 60);

/// What a cached read fails with.
///
/// moka hands the loser of a race an `Arc` of the winner's error, so anything
/// the cache returns has to be cloneable, and `anyhow::Error` is not. This is
/// the shape that survives both the cached and the uncached path, and it keeps
/// the RPC failure typed. [`should_retry`](crate::retry::should_retry)
/// classifies exactly that type, so a cache that flattened it to text would
/// quietly turn every transient failure into a permanent one for anyone who
/// turned a TTL on.
///
/// It implements [`std::error::Error`], so a caller using `anyhow` still writes
/// `?`.
///
/// Nothing that renders it prints the endpoint URL: not `Display`, not `Debug`,
/// not a walk of `source`. A paid RPC provider keeps its API key in that URL,
/// and this type is what a caller holds and logs. The typed failure is still
/// there for anyone who asks for it by name, with
/// [`rpc_error`](CachedReadError::rpc_error).
#[derive(Clone)]
pub enum CachedReadError {
    /// The call itself failed. [`CachedReadError::rpc_error`] hands the typed
    /// failure to the retry classifier.
    Rpc(Arc<client_error::Error>),
    /// The call answered, and the answer was not a valid answer to the
    /// question. No number of attempts changes that.
    Answer(String),
}

impl CachedReadError {
    /// The typed RPC failure, when that is what went wrong. It is `None` for an
    /// answer this crate rejected, which is never worth retrying.
    pub fn rpc_error(&self) -> Option<&client_error::Error> {
        match self {
            Self::Rpc(err) => Some(err),
            Self::Answer(_) => None,
        }
    }
}

impl std::fmt::Debug for CachedReadError {
    /// A derived `Debug` would print the client error's own `Debug`, URL and
    /// all, straight into any `error = ?err` log line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rpc(err) => write!(f, "Rpc({})", crate::retry::redacted(err)),
            Self::Answer(why) => write!(f, "Answer({why:?})"),
        }
    }
}

impl std::fmt::Display for CachedReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Never `{err}`. A client error renders its own request URL, and a
            // paid endpoint keeps its API key there. See `retry::redacted`.
            Self::Rpc(err) => write!(f, "{}", crate::retry::redacted(err)),
            Self::Answer(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for CachedReadError {
    /// There is no source on purpose. Returning the client error here would
    /// hand the URL back to every `{:#}` and every structured logger that walks
    /// the chain, which is the leak `Display` above exists to close. A caller
    /// that wants the typed failure asks for it by name, with
    /// [`rpc_error`](CachedReadError::rpc_error).
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

impl From<client_error::Error> for CachedReadError {
    fn from(err: client_error::Error) -> Self {
        Self::Rpc(Arc::new(err))
    }
}

/// A time-to-live cache where concurrent cold readers of one key collapse into
/// the single upstream call the first of them is already making. A zero TTL
/// holds nothing at all.
///
/// A read against a live TTL runs in a task of its own, which is why this needs
/// a tokio runtime. moka makes the first caller of a key the owner of the fetch
/// and parks the rest on it. It reads a dropped owner as the fetch aborting,
/// wakes every parked caller to restart it, and bounds that restart loop with
/// an `assert!`. So on a key a per-request handler reads, where a caller going
/// away is routine, the reader that panics is a parked one. Owning the fetch
/// from a task of its own, which a caller going away does not touch, is what
/// stops the loop before it starts.
struct TtlCache<K, V> {
    entries: Option<Cache<K, V>>,
}

impl<K, V> TtlCache<K, V>
where
    K: std::hash::Hash + Eq + Clone + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
{
    fn new(ttl: Duration) -> Self {
        Self {
            entries: (!ttl.is_zero()).then(|| {
                Cache::builder()
                    .max_capacity(MAX_ENTRIES)
                    .time_to_live(ttl.min(MAX_TTL))
                    .build()
            }),
        }
    }

    /// The `Send + 'static` bound on the fetch is what lets it outlive the
    /// caller that started it. The uncached path awaits it in place; the cached
    /// path hands it to a task, which runs in the caller's span so the upstream
    /// call stays in the request's trace either way.
    async fn get<F, Fut>(&self, key: K, fetch: F) -> Result<V, CachedReadError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<V, CachedReadError>> + Send + 'static,
    {
        let Some(entries) = &self.entries else {
            return fetch().await;
        };
        let entries = entries.clone();
        let upstream_read = fetch();
        let owned_read =
            async move { entries.try_get_with(key, upstream_read).await }.in_current_span();
        match tokio::spawn(owned_read).await {
            // Cloning the `Arc` moka hands the loser of a race is what makes
            // this the same error the uncached path above returns, in both text
            // and type.
            Ok(result) => result.map_err(|err| (*err).clone()),
            // Re-raising the fetch's own panic leaves it on the caller's stack,
            // which is where awaiting the fetch directly would have left it.
            // The other way a `JoinError` arrives is the runtime cancelling the
            // task on its way down. A `CachedReadError` says what the call
            // answered, and it has no variant for "the runtime went away", so a
            // caller handed either of the two would retry a read nothing can
            // serve or answer around it. That one panics instead.
            Err(err) => match err.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                Err(cancelled) => panic!("the runtime cancelled a cached read: {cancelled}"),
            },
        }
    }
}

/// The read path's shared read-through cache over one [`RpcClient`].
///
/// Every method here holds its answer for the TTL the cache was built with, so
/// calling one means accepting an answer shared with every other caller. The
/// client itself stays reachable as [`RpcCache::rpc`] for the reads that must
/// not be shared: a routed account read, a simulation, a send.
pub struct RpcCache {
    rpc: Arc<RpcClient>,
    cached_accounts: TtlCache<Box<[Pubkey]>, Arc<[Option<Account>]>>,
    cached_epoch_info: TtlCache<(), EpochInfo>,
}

/// `RpcClient` has no `Debug` upstream, so this is written out to keep one off
/// the public surface. Its URL is the field worth printing and the one that
/// cannot be: a paid endpoint keeps its API key there. See `retry::redacted`.
impl std::fmt::Debug for RpcCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcCache")
            // Both caches are built from one TTL, so one flag says whether this
            // is `new` with a live TTL or `uncached`.
            .field("caching", &self.cached_accounts.entries.is_some())
            .finish_non_exhaustive()
    }
}

impl RpcCache {
    /// Every cached read holds its answer for `ttl`. A TTL past a thousand years
    /// is taken as a thousand years.
    pub fn new(rpc: Arc<RpcClient>, ttl: Duration) -> Self {
        Self {
            rpc,
            cached_accounts: TtlCache::new(ttl),
            cached_epoch_info: TtlCache::new(ttl),
        }
    }

    /// The same surface with every TTL at zero, so each call goes upstream and
    /// nothing is held. A caller that wants no caching takes the same code path
    /// rather than a second one.
    pub fn uncached(rpc: Arc<RpcClient>) -> Self {
        Self::new(rpc, Duration::ZERO)
    }

    /// The client the cached reads go through, for the reads that must not be
    /// shared across callers.
    pub fn rpc(&self) -> &Arc<RpcClient> {
        &self.rpc
    }

    /// One `getMultipleAccounts` for the whole batch, answered in the order the
    /// keys were given.
    ///
    /// The entry is keyed by the exact slice, so `[a]`, `[a, b]` and `[b, a]`
    /// are three entries read at three different moments, and two of them can
    /// hold disagreeing copies of `a` at the same time. That makes this cheap
    /// for the one fixed batch a service asks for on every request, and wrong
    /// for a batch assembled per request. Put that kind of read on
    /// [`RpcCache::rpc`].
    pub async fn accounts(
        &self,
        keys: &[Pubkey],
    ) -> Result<Arc<[Option<Account>]>, CachedReadError> {
        let batch: Box<[Pubkey]> = keys.into();
        let rpc = self.rpc.clone();
        self.cached_accounts
            .get(batch.clone(), move || async move {
                let accounts = rpc.get_multiple_accounts(&batch).await?;
                // Callers index this by the position of their key, so a short
                // response is a wrong answer rather than a partial one.
                if accounts.len() != batch.len() {
                    return Err(CachedReadError::Answer(format!(
                        "getMultipleAccounts returned {} accounts for {} keys",
                        accounts.len(),
                        batch.len()
                    )));
                }
                Ok(accounts.into())
            })
            .await
    }

    /// One account, `None` if the chain does not have it.
    pub async fn maybe_account(&self, key: &Pubkey) -> Result<Option<Account>, CachedReadError> {
        // `accounts` rejects a response that is not one entry per key, so the
        // single-key batch has exactly one.
        let accounts = self.accounts(std::slice::from_ref(key)).await?;
        Ok(accounts
            .first()
            .cloned()
            .expect("accounts returns one entry per key"))
    }

    /// One account, an error if the chain does not have it.
    pub async fn account(&self, key: &Pubkey) -> Result<Account, CachedReadError> {
        self.maybe_account(key)
            .await?
            .ok_or_else(|| CachedReadError::Answer(format!("account {key} not found")))
    }

    /// The current epoch and the slot within it, held for the TTL.
    ///
    /// The slot is a lower bound on the chain's, behind by at most the TTL's
    /// worth of slots. The epoch number is the field that matters, and it is a
    /// step function, so for a TTL's width around a boundary this answers with
    /// the epoch that has just ended.
    pub async fn epoch_info(&self) -> Result<EpochInfo, CachedReadError> {
        let rpc = self.rpc.clone();
        self.cached_epoch_info
            .get((), move || async move { Ok(rpc.get_epoch_info().await?) })
            .await
    }
}

#[cfg(test)]
#[path = "cache_test.rs"]
mod cache_test;
