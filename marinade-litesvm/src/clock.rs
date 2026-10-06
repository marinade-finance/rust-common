//! Setting the clock epoch, rather than warping slots to reach it.

use litesvm::LiteSVM;
use solana_clock::Clock;

/// Moves the chain to `epoch`, leaving every other clock field alone.
///
/// It sets the epoch instead of warping slots to reach it. litesvm's sysvars
/// are settable, so nothing has to compute a slot from an epoch schedule and a
/// test can start arbitrarily far in.
///
/// `leader_schedule_epoch` follows at `epoch + 1`, because no cluster is ever in
/// a state where the schedule epoch trails the epoch.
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
