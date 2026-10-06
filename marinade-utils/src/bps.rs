/// What fraction **is** `value` of `max`, in basis points, rounded down.
///
/// It complements [`apply_bps`] rather than duplicating or inverting it. This
/// one measures a ratio and that one applies one, and floor rounding means a
/// round-trip need not give you back what you put in: `bps(1, 3)` is `3333`, and
/// `apply_bps(3, 3333)` is `0`, not `1`. Read the direction backwards and every
/// payout computed from the result is wrong.
///
/// ```
/// # use marinade_utils::{bps, apply_bps};
/// assert_eq!(bps(250, 1_000), 2_500);          // 250 is 25% of 1000
/// assert_eq!(apply_bps(1_000, 2_500), 250);    // 25% of 1000 is 250
/// ```
///
/// It widens to `u128` before multiplying. On `u64`, `10_000 * value` overflows
/// once `value` passes `u64::MAX / 10_000`, which is about 1.84e15 lamports and
/// well inside routine balances; that wraps in release and panics in debug. The
/// `u128` product cannot overflow. Narrowing back to `u64` only can for a ratio
/// far above 100%, meaning `value` more than `u64::MAX / 10_000` times `max`,
/// and that panics rather than wrapping.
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
/// It complements [`bps`] rather than duplicating it. That one measures a
/// ratio, this one applies one.
///
/// It widens to `u128` so a large amount cannot overflow before the divide. The
/// same computation on `u64`, `amount.saturating_mul(rate_bps) / 10_000`, caps
/// the product at `u64::MAX` before dividing, so it quietly truncates a large
/// payout instead of scaling it. Rates above `10_000`, meaning over 100%, are in
/// domain, so the `u128` product can exceed `u64::MAX`. Narrowing back panics
/// rather than wrapping.
///
/// # Argument order
///
/// `amount` first, `rate_bps` second. Both are `u64`, so a swapped call compiles
/// silently, and because the multiply is commutative it even returns the same
/// number today. A later change to the body could turn that undetected swap into
/// a wrong payout.
///
/// # Panics
///
/// When the result exceeds `u64::MAX`. That needs a rate well above 100%
/// applied to a large amount.
pub fn apply_bps(amount: u64, rate_bps: u64) -> u64 {
    u64::try_from(amount as u128 * rate_bps as u128 / 10_000u128)
        .expect("apply_bps result exceeds u64")
}
