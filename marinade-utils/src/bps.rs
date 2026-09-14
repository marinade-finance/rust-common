/// What fraction **is** `value` of `max`, in basis points, rounded down.
///
/// Complementary to [`apply_bps`], not a synonym and not a true inverse: this
/// one *measures* a ratio, that one *applies* one, and floor rounding means a
/// round-trip need not return the input (`bps(1, 3)` is `3333`, and
/// `apply_bps(3, 3333)` is `0`, not `1`). Reading the direction backwards changes
/// every payout computed from the result.
///
/// ```
/// # use marinade_utils::{bps, apply_bps};
/// assert_eq!(bps(250, 1_000), 2_500);          // 250 is 25% of 1000
/// assert_eq!(apply_bps(1_000, 2_500), 250);    // 25% of 1000 is 250
/// ```
///
/// Widens to `u128` before multiplying: on `u64`, `10_000 * value` overflows
/// once `value` passes `u64::MAX / 10_000` (about 1.84e15 lamports, well inside
/// routine balances), wrapping in release and panicking in debug. The `u128`
/// product cannot overflow, and the narrowing back to `u64` only can for a ratio
/// far above 100% (`value` more than `u64::MAX / 10_000` times `max`), which
/// panics rather than wrapping.
///
/// # Panics
///
/// When `max` is zero, and when the basis-point result exceeds `u64::MAX`.
pub fn bps(value: u64, max: u64) -> u64 {
    assert!(max > 0, "Cannot calculate bps from values: {value}, {max}");
    u64::try_from(10_000u128 * value as u128 / max as u128).expect("bps result exceeds u64")
}

/// **Apply** a rate expressed in basis points to an amount, rounding down.
///
/// Complementary to [`bps`], not a synonym: that one measures a ratio, this one
/// applies one.
///
/// Widens to `u128` so a large amount cannot overflow before the divide: the
/// same computation on `u64`, `amount.saturating_mul(rate_bps) / 10_000`, caps
/// the product at `u64::MAX` before the division and so silently truncates a
/// large payout rather than scaling it. Rates above `10_000` (over 100%) are in
/// domain, so the `u128` product can exceed `u64::MAX`; the narrowing back
/// panics rather than wrapping.
///
/// # Argument order
///
/// `amount` first, `rate_bps` second — both `u64`, so a swapped call compiles
/// silently and, the multiply being commutative, even returns the same number
/// today; a later change to the body could turn that undetected swap into a wrong
/// payout.
///
/// # Panics
///
/// When the result exceeds `u64::MAX`, reachable only with a rate well above
/// 100% applied to a large amount.
pub fn apply_bps(amount: u64, rate_bps: u64) -> u64 {
    u64::try_from(amount as u128 * rate_bps as u128 / 10_000u128)
        .expect("apply_bps result exceeds u64")
}
