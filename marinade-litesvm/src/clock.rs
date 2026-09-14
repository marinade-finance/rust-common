//! The clock epoch, set rather than warped to.

use litesvm::LiteSVM;
use solana_clock::Clock;

/// Moves the chain to `epoch`, leaving every other clock field alone.
///
/// Sets the epoch directly instead of warping slots: litesvm's sysvars are
/// settable, so nothing has to compute a first slot from an epoch schedule, and
/// a test is free to start in an arbitrarily large epoch.
///
/// `leader_schedule_epoch` follows at `epoch + 1` — the schedule for the next
/// epoch is what a real cluster has already computed — because a clock whose
/// schedule epoch trails its epoch is a state no cluster is ever in.
///
/// # Panics
///
/// On `u64::MAX`, which has no next epoch to schedule. Loudly, rather than
/// storing the `0` the wrapping add would leave in `leader_schedule_epoch`.
pub fn set_clock_epoch(svm: &mut LiteSVM, epoch: u64) {
    let mut clock = svm.get_sysvar::<Clock>();
    clock.epoch = epoch;
    clock.leader_schedule_epoch = epoch
        .checked_add(1)
        .expect("epoch u64::MAX has no next leader schedule epoch");
    svm.set_sysvar(&clock);
}

#[cfg(test)]
#[path = "clock_test.rs"]
mod clock_test;
