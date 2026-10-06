//! Byte offsets into a serialized `StakeStateV2`, for `memcmp` RPC filters and
//! for slicing an account's data.
//!
//! The names drop the `_OFFSET` suffix because the module name already says it.
//!
//! `tests/stake_layout.rs` checks these against a real serialized
//! `StakeStateV2`, once in `marinade-solana-3x` for the 3.x band and once in
//! `marinade-solana-2x` for 2.x. Those are the only places the numbers are
//! confirmed against a Solana crate instead of restated, and each band needs
//! its own because a layout that had drifted would leave the `memcmp` filters
//! matching nothing. Downstream that reads as "no stake accounts", not as an
//! error.

/// Offset of `Meta.authorized.staker` in a serialized `StakeStateV2`:
/// 4 (enum tag) + 8 (`rent_exempt_reserve`).
pub const STAKE_AUTHORITY: usize = 12;

/// Offset of `Meta.authorized.withdrawer`.
pub const WITHDRAW_AUTHORITY: usize = STAKE_AUTHORITY + 32;

/// Serialized length of a `StakeStateV2` account, for `DataSize` filters
/// (`RpcFilterType::DataSize(STATE_LEN as u64)`).
pub const STATE_LEN: usize = 200;
