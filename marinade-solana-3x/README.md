# marinade-solana-3x

The band-specific Solana RPC surface for repositories pinned to the 3.x majors.
`stake_by_authority_filters` builds `memcmp` stake-account filters, identical to
the 2.x crate's copy, and `retry` gives you `SolanaRetryConfig` for the RPC
exponential-backoff curve plus `should_retry`, a classifier that flags transport
failures and node-behind JSON-RPC codes as worth another attempt. The retry loop
itself stays out: one service rotates a pool of clients, another always hits a
single one, and each wants to flip its own health handle on a failure, so that
loop is left as per-service policy. Band-independent knowledge lives in
`marinade-solana-utils`.

This crate takes the 3.x band alone, so none of the Solana crates it brings in
belongs to the 2.x band. A consumer that spans both bands can depend on this
crate and `marinade-solana-2x` at once.

Behind the non-default `rpc` feature, the crate also carries two wrappers
around a live client: `timing::TimedRpcSender`, which logs every JSON-RPC call
slower than its threshold along with the transport's running rate-limited
total, and `cache::RpcCache`, a read-through TTL cache for the reads whose
answer is the same for every caller. Turning `rpc` on costs 118 more crates,
including moka, borsh and a compression set (zstd, brotli, flate2) that come in
through `solana-rpc-client`.

A burst of concurrent cold readers of one key in `RpcCache` collapses into the
single upstream call the first of them is already making. A zero TTL
(`RpcCache::uncached`) holds nothing at all, and either way a failure comes back
as the same `CachedReadError`, so `retry::should_retry` can still classify it.
A cached read runs its upstream call from a task of its own, so it wants a
tokio runtime, and a caller that goes away mid-flight leaves the call running
for whoever else is waiting on that key rather than cancelling it.

Two things worth knowing before you rely on this. Neither `CachedReadError` nor
`retry::redacted` ever prints the endpoint URL: a paid RPC provider keeps its
API key there, and rendering the underlying client error directly would put it
in every log line and error message downstream. And `RpcCache` doesn't cache
the blockhash — a held blockhash is an older one, and it spends the 150 blocks
it's valid for while it waits. Read it fresh with
`RpcCache::rpc().get_latest_blockhash()`.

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

Behind the non-default `keypair` feature, `keypair::parse` loads a signer from
solana-keygen's JSON byte array or from the path of its file, so a key mounted
as a file stays out of the process environment. `keypair::deserialize` is the
same as a serde `deserialize_with` function; a confique config takes it as
`#[config(env = "OPERATOR_KEYPAIR", deserialize_with = marinade_solana_3x::keypair::deserialize)]`
on a `Keypair` or an `Option<Keypair>` field. An error never repeats the input,
not even as a path, since a mistyped secret would be printed as one.

```toml
[dependencies]
marinade-solana-3x = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>", features = ["keypair"] }
serde = { version = "1", features = ["derive"] }
# The snippet below names the keypair crate directly; it is not re-exported.
solana-keypair = "3"
```

```rust
use marinade_solana_3x::keypair;
use serde::Deserialize;
use solana_keypair::{Keypair, Signer, write_keypair};

#[derive(Deserialize)]
pub struct Config {
    #[serde(deserialize_with = "keypair::deserialize")]
    pub operator: Keypair,
}

let generated = Keypair::new();
let text = write_keypair(&generated, &mut Vec::new()).unwrap();
let loaded = keypair::parse(&text).unwrap();
assert_eq!(loaded.pubkey(), generated.pubkey());
```

Behind the non-default `offchain-message` feature, `offchain_message::OffchainMessage`
builds, parses, signs and verifies off-chain messages to the
[spec](https://docs.anza.xyz/proposals/off-chain-message-signing), v0 and v1.
The bytes match `@solana/kit`. `solana-offchain-message` 3.x and 4.x leave the
signer list out of v0, so they cannot parse a v0 message from `@solana/kit`, and they
have no v1.

```toml
[dependencies]
marinade-solana-3x = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>", features = ["offchain-message"] }
# The snippet below names the keypair crate directly; it is not re-exported.
solana-keypair = "3"
```

```rust
use marinade_solana_3x::offchain_message::{OffchainMessage, VersionInput};
use solana_keypair::{Keypair, Signer};

let keypair = Keypair::new();
let message = OffchainMessage::new(VersionInput::V1, &[keypair.pubkey()], b"hello").unwrap();
let signature = message.sign(&keypair).unwrap();

let parsed = OffchainMessage::deserialize(&message.serialize().unwrap()).unwrap();
assert!(parsed.verify(&keypair.pubkey(), &signature).unwrap());
```
