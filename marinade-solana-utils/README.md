# marinade-solana-utils

Solana domain knowledge that keeps the same value or byte offset whatever
`solana-sdk` major a consumer is on: `stake_offset`'s serialized `StakeStateV2`
byte offsets, the stake-account rent-exempt reserve, and the minimum
delegation. Every value here is a plain integer, so the crate carries no
dependencies and names no Solana crate at any version, and any repo can take
it on either band, or on neither.

`stake_offset` gives you `STAKE_AUTHORITY`, `WITHDRAW_AUTHORITY` and
`STATE_LEN`: the byte ranges a `memcmp` RPC filter needs to find stake
accounts by authority, and the same ranges to slice the authorities back out
of account data you already fetched. Naming no Solana type means this crate
can't check its own numbers against a real `StakeStateV2`, so two other
crates do it instead: `marinade-solana-3x/tests/stake_layout.rs` serializes one
for the 3.x band, `marinade-solana-2x/tests/stake_layout.rs` does the same for
2.x, and both compare their bytes against these offsets.

`STAKE_ACCOUNT_RENT_EXEMPT_LAMPORTS` and `STAKE_MINIMUM_DELEGATION_LAMPORTS`
are snapshots of cluster state, not live reads. Build against them, but if a
check has to agree with the cluster, call `getStakeMinimumDelegation` or read
the `Rent` sysvar instead — a sysvar being a read-only account the runtime
itself writes.

Band-independence stops at 1.17. `solana-stake-program` 2.3, 3.0 and 3.1 all
re-export their state types from `solana-stake-interface`, so the same
offsets hold across both bands. 1.17 re-exported them from `solana_sdk`
instead, so this crate never covered the 1.17 and 1.18 repos.

The crate needs Rust 1.85, edition 2024's floor, since it has no dependencies
of its own to raise it any higher.

```toml
[dependencies]
marinade-solana-utils = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
```

```rust
use marinade_solana_utils::stake_offset;

// The bytes of a stake account, however they were fetched.
let account_data = [0u8; stake_offset::STATE_LEN];
let staker = &account_data[stake_offset::STAKE_AUTHORITY..stake_offset::STAKE_AUTHORITY + 32];
assert_eq!(staker.len(), 32);
```
