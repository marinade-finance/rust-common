use crate::{apply_bps, bps};

#[test]
fn bps_measures_a_ratio() {
    assert_eq!(bps(250, 1_000), 2_500);
    assert_eq!(bps(0, 1_000), 0);
    assert_eq!(bps(1_000, 1_000), 10_000);
    assert_eq!(bps(2_000, 1_000), 20_000);
}

#[test]
fn bps_rounds_down() {
    assert_eq!(bps(1, 3), 3_333);
}

/// The `u128` intermediate is load-bearing here too: `10_000 * value` on `u64`
/// wraps once `value` passes `u64::MAX / 10_000`, so a large `value` measured
/// against a large `max` must still give the true ratio.
#[test]
fn bps_does_not_overflow_before_the_divide() {
    let value = 1_000_000_000_000_000_000u64; // 1e18, past u64::MAX / 10_000
    let max = 2_000_000_000_000_000_000u64; // 2e18
    assert_eq!(bps(value, max), 5_000); // exactly 50%

    // The naive u64 form overflows on the multiply and answers something else.
    assert_ne!(10_000u64.wrapping_mul(value) / max, 5_000);
}

#[test]
#[should_panic(expected = "Cannot calculate bps from values: 1, 0")]
fn bps_rejects_a_zero_max() {
    bps(1, 0);
}

#[test]
fn apply_bps_applies_a_rate() {
    assert_eq!(apply_bps(1_000, 2_500), 250);
    assert_eq!(apply_bps(1_000, 0), 0);
    assert_eq!(apply_bps(1_000, 10_000), 1_000);
}

#[test]
fn apply_bps_rounds_down() {
    assert_eq!(apply_bps(3, 3_333), 0);
    assert_eq!(apply_bps(1, 9_999), 0);
}

/// The `u128` intermediate is the point of the function: the same arithmetic on
/// `u64` saturates on the multiply and answers something else entirely.
#[test]
fn apply_bps_does_not_saturate_before_the_divide() {
    let amount = 3_000_000_000_000_000_000u64; // 3e18, well inside u64
    assert_eq!(apply_bps(amount, 5_000), 1_500_000_000_000_000_000);

    let saturating_u64 = amount.saturating_mul(5_000) / 10_000;
    assert_ne!(saturating_u64, 1_500_000_000_000_000_000);
}

/// A rate above 100% is in domain, so the `u128` product can exceed `u64::MAX`;
/// as long as the scaled result still fits, it comes back correct not wrapped.
#[test]
fn apply_bps_handles_a_rate_above_one_hundred_percent() {
    // 1e18 lamports at 30_000 bps (300%) scales to 3e18, still inside u64.
    assert_eq!(
        apply_bps(1_000_000_000_000_000_000, 30_000),
        3_000_000_000_000_000_000
    );
}

/// The narrowing back to `u64` panics on a genuine overflow instead of wrapping
/// to a wrong payout: `u64::MAX` at 200% scales past `u64::MAX`.
#[test]
#[should_panic(expected = "apply_bps result exceeds u64")]
fn apply_bps_panics_when_the_result_exceeds_u64() {
    apply_bps(u64::MAX, 20_000);
}

/// Only where the ratio divides exactly. The module doc gives the
/// counterexample the other way — `bps(1, 3)` is 3333 and `apply_bps(3, 3333)`
/// is 0 — and the README calls treating these two as one arithmetic the
/// migration hazard.
#[test]
fn bps_and_apply_bps_round_trip_when_the_ratio_is_exact() {
    for (value, max) in [(250u64, 1_000u64), (1, 4), (7, 700), (0, 9)] {
        assert_eq!(apply_bps(max, bps(value, max)), value);
    }
}

/// Why a swapped adoption is silent: the body is a commutative product, so the
/// two argument orders agree today. If this ever fails, the body has grown an
/// asymmetry and every rate-first call site must be re-read before relying on
/// the swap.
#[test]
fn apply_bps_is_commutative_so_a_swap_is_silent() {
    for (a, b) in [(1_000u64, 2_500u64), (7, 9_999), (u32::MAX as u64, 1)] {
        assert_eq!(apply_bps(a, b), apply_bps(b, a));
    }
}
