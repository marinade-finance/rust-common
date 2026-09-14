//! A read-through TTL cache over one [`RpcClient`], for the reads a service
//! makes on every request but whose answer is the same for every caller.
//!
//! The split is the point: the request-independent accounts and the epoch are
//! read once per TTL for every concurrent caller, while [`RpcCache::rpc`] stays
//! reachable for the reads that must stay per-request.
//!
//! **The blockhash is deliberately not here.** A held blockhash is an older
//! blockhash, and a transaction built on one pays for the age out of the 150
//! blocks it stays valid for — a TTL picked for account reads is not a TTL
//! anyone chose for that. `RpcCache::rpc.get_latest_blockhash()` reads it.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use moka::future::Cache;
use solana_account::Account;
use solana_epoch_info::EpochInfo;
use solana_pubkey::Pubkey;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use solana_rpc_client_api::client_error;

/// Enough for a service's fixed set of keys and then some. It is a bound, not a
/// target: an entry is keyed by exactly what was asked for, so a caller that
/// varies its requests would otherwise grow the cache without end.
///
/// It counts *entries*, not bytes. One entry is a whole `getMultipleAccounts`
/// answer, so what the bound costs in memory is however much account data the
/// widest batch the caller asks for carries.
const MAX_ENTRIES: u64 = 1024;

/// moka's builder panics on a time-to-live past a thousand years, so a caller
/// spelling "hold it forever" as [`Duration::MAX`] would take the whole process
/// down inside [`RpcCache::new`]. A thousand years is that caller's intent
/// exactly, so the TTL saturates here rather than reaching the assertion.
const MAX_TTL: Duration = Duration::from_secs(1_000 * 365 * 24 * 60 * 60);

/// What a cached read fails with.
///
/// moka hands the loser of a race an `Arc` of the winner's error, so anything
/// the cache returns has to be cloneable — which `anyhow::Error` is not. This is
/// the shape that survives both the cached and the uncached path, and it keeps
/// the RPC failure **typed**: [`should_retry`](crate::retry::should_retry)
/// classifies exactly that type, so a cache that flattened it to text would
/// quietly turn every transient failure into a permanent one for anyone who
/// enabled a TTL.
///
/// It implements [`std::error::Error`], so an `anyhow`-using caller still
/// writes `?`.
///
/// **No rendering of it prints the endpoint URL** — not `Display`, not `Debug`,
/// not a walk of `source`. A paid RPC provider keeps its API key in that URL,
/// and this type is what a caller holds and logs. The typed failure is still
/// there for anyone who asks by name: [`rpc_error`](CachedReadError::rpc_error).
#[derive(Clone)]
pub enum CachedReadError {
    /// The call itself failed. [`CachedReadError::rpc_error`] hands the typed
    /// failure to the retry classifier.
    Rpc(Arc<client_error::Error>),
    /// The call answered, and the answer was not a valid answer to the
    /// question — so no attempt count changes it.
    Answer(String),
}

impl CachedReadError {
    /// The typed RPC failure, when that is what went wrong. `None` for an
    /// answer this crate rejected, which is never worth retrying.
    pub fn rpc_error(&self) -> Option<&client_error::Error> {
        match self {
            Self::Rpc(err) => Some(err),
            Self::Answer(_) => None,
        }
    }
}

impl std::fmt::Debug for CachedReadError {
    /// Derived `Debug` would print the client error's own `Debug`, URL and all,
    /// straight into any `error = ?err` log line.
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
            // Never `{err}`: a client error renders its own request URL, and a
            // paid endpoint keeps its API key there. See `retry::redacted`.
            Self::Rpc(err) => write!(f, "{}", crate::retry::redacted(err)),
            Self::Answer(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for CachedReadError {
    /// **No source.** Returning the client error here would hand the URL back
    /// to every `{:#}` and every structured logger that walks the chain, which
    /// is the leak `Display` above exists to close. A caller that wants the
    /// typed failure asks for it by name, with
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

/// Time-to-live cache in which concurrent cold readers of one key collapse into
/// the single upstream call the first of them is already making, and a zero TTL
/// holds nothing at all.
pub(crate) struct TtlCache<K, V> {
    entries: Option<Cache<K, V>>,
}

impl<K, V> TtlCache<K, V>
where
    K: std::hash::Hash + Eq + Clone + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
{
    pub(crate) fn new(ttl: Duration) -> Self {
        Self {
            entries: (!ttl.is_zero()).then(|| {
                Cache::builder()
                    .max_capacity(MAX_ENTRIES)
                    .time_to_live(ttl.min(MAX_TTL))
                    .build()
            }),
        }
    }

    pub(crate) async fn get<F, Fut>(&self, key: K, fetch: F) -> Result<V, CachedReadError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<V, CachedReadError>>,
    {
        let Some(entries) = &self.entries else {
            return fetch().await;
        };
        // Cloning the `Arc` moka hands the loser of a race is what makes this
        // the same error the uncached path above returns — text and type both.
        entries
            .try_get_with(key, fetch())
            .await
            .map_err(|err| (*err).clone())
    }
}

/// The read path's shared read-through cache over one [`RpcClient`].
///
/// Every method here holds its answer for the TTL the cache was built with, so
/// each one is a read whose answer the caller accepts as shared. The client
/// itself stays reachable as [`RpcCache::rpc`] for the reads that must not be —
/// a routed account read, a simulation, a send.
pub struct RpcCache {
    /// The client the cached reads go through, for the reads that must not be
    /// shared across callers.
    pub rpc: Arc<RpcClient>,
    cached_accounts: TtlCache<Box<[Pubkey]>, Arc<[Option<Account>]>>,
    cached_epoch_info: TtlCache<(), EpochInfo>,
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

    /// The same surface with every TTL at zero: each call goes upstream, and
    /// nothing is held. The caller that wants no caching gets the same code
    /// path rather than a second one.
    pub fn uncached(rpc: Arc<RpcClient>) -> Self {
        Self::new(rpc, Duration::ZERO)
    }

    /// One `getMultipleAccounts` for the whole batch, answered in the order the
    /// keys were given.
    ///
    /// The entry is keyed by the exact slice, so `[a]`, `[a, b]` and `[b, a]` are
    /// three entries read at three different moments — and two of them can hold
    /// disagreeing copies of `a` at once. That is what makes this cheap for the
    /// one fixed batch a service asks for on every request, and wrong for a
    /// batch assembled per request: such a read belongs on [`RpcCache::rpc`].
    pub async fn accounts(
        &self,
        keys: &[Pubkey],
    ) -> Result<Arc<[Option<Account>]>, CachedReadError> {
        self.cached_accounts
            .get(keys.into(), || async {
                let accounts = self.rpc.get_multiple_accounts(keys).await?;
                // Callers index this by the position of their key, so a short
                // response is a wrong answer rather than a partial one.
                if accounts.len() != keys.len() {
                    return Err(CachedReadError::Answer(format!(
                        "getMultipleAccounts returned {} accounts for {} keys",
                        accounts.len(),
                        keys.len()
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
    /// The slot is a lower bound on the chain's, out by at most the TTL's worth
    /// of slots — but the **epoch number** is the field that matters, and it is
    /// a step function: for a TTL's width around a boundary this answers with
    /// the epoch that has just ended.
    pub async fn epoch_info(&self) -> Result<EpochInfo, CachedReadError> {
        self.cached_epoch_info
            .get((), || async { Ok(self.rpc.get_epoch_info().await?) })
            .await
    }
}
