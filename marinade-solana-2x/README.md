# marinade-solana-2x

The band-specific Solana RPC surface for repositories pinned to the 2.x majors.
`stake_by_authority_filters` builds the `memcmp` filters that find stake
accounts by staker or withdrawer authority. It does no IO, so the same filters
drive both `getProgramAccounts` and `program_subscribe`. Pass `None` for both
and you get back an empty vec rather than an error — that's the unfiltered
case, a full scan of every stake account on the cluster. The byte offsets the
filters use don't depend on the band, so they live in `marinade-solana-utils`
instead of here.

This crate takes the 2.x band alone, so none of the Solana crates it brings in
belongs to the 3.x band. A consumer that spans both bands can depend on this
crate and `marinade-solana-3x` at the same time. RPC retry, call timing, and
the read-through cache all live in `marinade-solana-3x` — this crate only
builds filters.

```toml
[dependencies]
marinade-solana-2x = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
# The snippet below names the pubkey crate of this band directly.
solana-pubkey = "2"
```

```rust
use marinade_solana_2x::stake_by_authority_filters;
use solana_pubkey::Pubkey;

let staker = Pubkey::new_unique();
let filters = stake_by_authority_filters(Some(&staker), None);
assert_eq!(filters.len(), 1);
```
