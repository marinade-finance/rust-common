# marinade-solana-3x

The band-specific Solana RPC surface for repositories pinned to the 3.x majors.
`stake_by_authority_filters` builds `memcmp` stake-account filters (identical to
the 2.x crate's copy), and `retry` provides the RPC exponential-backoff curve and
a transient-error classifier that retries transport failures and node-behind
JSON-RPC codes. Band-independent knowledge lives in `marinade-solana-utils`.

Behind the non-default `rpc` feature — which adds `solana-rpc-client` and
`moka`, not the reqwest/tokio tree, since `solana-rpc-client-api` brings that in
either way — the crate also carries two wrappers around a live client:
`timing::TimedRpcSender`, which logs every JSON-RPC call slower than its
threshold along with the transport's running rate-limited total, and
`cache::RpcCache`, a read-through TTL cache for the reads whose answer is the
same for every caller. A burst of concurrent cold readers of one key collapses
into the single upstream call the first of them is already making; a zero TTL
(`RpcCache::uncached`) holds nothing at all, and a failure comes back as the same
`CachedReadError` either way, so `retry::should_retry` can still classify it.
Nothing that error prints carries the endpoint URL, which is where a paid
provider keeps its API key.

The blockhash is not one of the cached reads. A held blockhash is an older one,
and it spends the 150 blocks it is valid for while it waits — `RpcCache::rpc`
reads it fresh.

A consumer that spans both bands may depend on this crate and `marinade-solana-2x`
at once.

```toml
[dependencies]
marinade-solana-3x = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>", features = ["rpc"] }
# The snippet below names the client crate directly; it is not re-exported.
solana-rpc-client = { version = "3.1", default-features = false }
```

```rust
use std::sync::Arc;
use std::time::Duration;

use marinade_solana_3x::cache::RpcCache;
use marinade_solana_3x::timing::{DEFAULT_SLOW_RPC_CALL, TimedRpcSender};
use solana_rpc_client::http_sender::HttpSender;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use solana_rpc_client::rpc_client::RpcClientConfig;

let sender = TimedRpcSender::new(
    HttpSender::new("http://localhost:8899"),
    DEFAULT_SLOW_RPC_CALL,
);
let rpc = Arc::new(RpcClient::new_sender(sender, RpcClientConfig::default()));
let cache = RpcCache::new(rpc, Duration::from_secs(2));
```
