//! The `StakeHistory` sysvar, populated with a schedule a test states.

use litesvm::LiteSVM;
use solana_clock::Clock;
use solana_stake_history::{StakeHistory, StakeHistoryEntry};

/// Installs `entries` as the whole `StakeHistory` sysvar — this replaces
/// whatever was there rather than adding to it.
///
/// **Give it a contiguous run of epochs.** `StakeHistory::get` answers by
/// indexing `latest_epoch - epoch` into the entries it holds, so a schedule with
/// a hole in it does not report the missing epoch as absent: it hands back a
/// neighbour's entry.
///
/// litesvm sizes the sysvar account to exactly the entries written, while a
/// program reading it through `StakeHistorySysvar` reads by offset out of what a
/// real cluster's dense 512-entry history would be. An epoch past the end of the
/// installed run therefore reads as *absent* on-chain — the offset exceeds the
/// account and the read yields `None` — while an epoch inside it but at the
/// wrong offset aborts the program on the stake interface's own epoch assert.
///
/// # Panics
///
/// Unless the epochs form a gap-free, duplicate-free run, and unless the clock
/// stands at the epoch after the newest entry — the two caller mistakes that
/// would otherwise be handed back as silently wrong data instead of a loud
/// failure. Call [`set_clock_epoch`](crate::set_clock_epoch) first:
/// `StakeHistorySysvar` reads the entry for `Clock.epoch - 1`, so a history
/// whose newest entry is not that epoch fails inside the program under test —
/// as an absent entry, or as the stake interface's own epoch assert — while
/// reading back correctly through `StakeHistory` in the harness.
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

/// The chain state a real cluster is in: the newest history entry is the epoch
/// that has just ended, so `Clock.epoch` is one past it.
fn assert_clock_follows_the_run(svm: &LiteSVM, entries: &[(u64, StakeHistoryEntry)]) {
    let Some(newest) = entries.iter().map(|(epoch, _)| *epoch).max() else {
        return;
    };
    let epoch = svm.get_sysvar::<Clock>().epoch;
    // `newest + 1` is the epoch the clock has to be at, and `u64::MAX` has no
    // such epoch — the same boundary `set_clock_epoch` refuses.
    let follows = newest
        .checked_add(1)
        .expect("a stake history ending at epoch u64::MAX has no clock to follow it");
    assert!(
        epoch == follows,
        "the clock is at epoch {epoch}, but the newest stake history entry is \
         {newest} — a program reading through StakeHistorySysvar looks up epoch \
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
                "stake history epochs must be a gap-free run; got {epochs:?} — \
                 StakeHistorySysvar reads by offset and would hand back a \
                 neighbour entry for a missing epoch"
            );
        }
    }
}

#[cfg(test)]
#[path = "stake_history_test.rs"]
mod stake_history_test;
