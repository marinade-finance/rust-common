//! Populating the `StakeHistory` sysvar with a schedule the test spells out.

use litesvm::LiteSVM;
use solana_clock::Clock;
use solana_stake_history::{StakeHistory, StakeHistoryEntry};

/// Installs `entries` as the whole `StakeHistory` sysvar, replacing it.
///
/// Call [`set_clock_epoch`](crate::set_clock_epoch) first. The asserts below
/// spell out what a run has to look like, and both mistakes they catch would
/// otherwise show up on-chain as quietly wrong data rather than as a failure.
///
/// litesvm sizes the sysvar account to exactly the entries you write, while a
/// program reads it by offset as if it were a real cluster's dense 512-entry
/// history. So an epoch past the installed run reads as absent on-chain, and one
/// inside it lands at the wrong offset and aborts on the stake interface's own
/// epoch assert.
pub fn populate_stake_history(
    svm: &mut LiteSVM,
    entries: impl IntoIterator<Item = (u64, StakeHistoryEntry)>,
) {
    let entries: Vec<(u64, StakeHistoryEntry)> = entries.into_iter().collect();
    assert_gap_free(&entries);
    assert_clock_follows_the_run(svm, &entries);
    let mut history = StakeHistory::default();
    for (epoch, entry) in entries {
        history.add(epoch, entry);
    }
    svm.set_sysvar(&history);
}

fn assert_clock_follows_the_run(svm: &LiteSVM, entries: &[(u64, StakeHistoryEntry)]) {
    let Some(newest) = entries.iter().map(|(epoch, _)| *epoch).max() else {
        return;
    };
    let epoch = svm.get_sysvar::<Clock>().epoch;
    let follows = newest
        .checked_add(1)
        .expect("a stake history ending at epoch u64::MAX has no clock to follow it");
    assert!(
        epoch == follows,
        "the clock is at epoch {epoch}, but the newest stake history entry is \
         {newest}. A program reading through StakeHistorySysvar looks up epoch \
         {}, which this history does not hold. Call set_clock_epoch(svm, {}) \
         first.",
        epoch.saturating_sub(1),
        follows
    );
}

fn assert_gap_free(entries: &[(u64, StakeHistoryEntry)]) {
    let mut epochs: Vec<u64> = entries.iter().map(|(epoch, _)| *epoch).collect();
    epochs.sort_unstable();
    for window in epochs.windows(2) {
        if let [prev, next] = window {
            assert!(
                *next == *prev + 1,
                "stake history epochs must be a gap-free run; got {epochs:?}. \
                 StakeHistorySysvar reads by offset and would hand back a \
                 neighbour entry for a missing epoch"
            );
        }
    }
}

#[cfg(test)]
#[path = "stake_history_test.rs"]
mod stake_history_test;
