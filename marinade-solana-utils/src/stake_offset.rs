//! Byte offsets into a serialized `StakeStateV2`, for `memcmp` RPC filters and
//! for slicing an account's data.
//!
//! The `_OFFSET` suffix is dropped from the names because the module already
//! says it. The layout is checked against a real serialized `StakeStateV2` in
//! `marinade-litesvm`'s `tests/stake_layout.rs`, the one place these numbers are
//! confirmed against a Solana crate rather than restated.

/// Offset of `Meta.authorized.staker` in a serialized `StakeStateV2`:
/// 4 (enum tag) + 8 (`rent_exempt_reserve`).
pub const STAKE_AUTHORITY: usize = 12;

/// Offset of `Meta.authorized.withdrawer`.
pub const WITHDRAW_AUTHORITY: usize = STAKE_AUTHORITY + 32;

/// Serialized length of a `StakeStateV2` account, for `DataSize` filters
/// (`RpcFilterType::DataSize(STATE_LEN as u64)`).
pub const STATE_LEN: usize = 200;

// The offsets above are checked against real serialized bytes in
// `marinade-litesvm/tests/stake_layout.rs`, which resolves the **3.x** Solana
// generation. `marinade-solana-2x` builds live `getProgramAccounts` filters
// from the same constants, and a 2.x layout that diverged would make those
// filters match nothing — which reads downstream as "no stake accounts" rather
// than as an error, with the ground-truth test still green.
