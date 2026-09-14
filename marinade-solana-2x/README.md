# marinade-solana-2x

The band-specific Solana RPC surface for repositories pinned to the 2.x majors.
`stake_by_authority_filters` builds the `memcmp` filters that find stake accounts
by staker and/or withdrawer authority, performing no IO so the same filters drive
both `getProgramAccounts` and `program_subscribe`. Band-independent knowledge —
the byte offsets these filters use — lives in `marinade-solana-utils`.

A consumer that spans both bands may depend on this crate and `marinade-solana-3x`
at once.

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
