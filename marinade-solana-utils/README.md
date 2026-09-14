# marinade-solana-utils

Band-independent Solana domain knowledge: serialized `StakeStateV2` byte offsets
(`stake_offset`), the stake-account rent-exempt reserve, and the minimum
delegation. Every item is a plain integer, so the crate has no dependencies and
works whatever `solana-sdk` major a consumer is pinned to.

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
