use litesvm::LiteSVM;
use solana_stake_history::{StakeHistory, StakeHistoryEntry};

use crate::clock::set_clock_epoch;
use crate::stake_history::populate_stake_history;

/// A cooling stake's schedule as a real cluster would have written it: the
/// effective balance stepping down while the deactivating half stays behind.
#[test]
fn the_installed_schedule_reads_back_epoch_by_epoch() {
    let mut svm = LiteSVM::new();
    let first = StakeHistoryEntry {
        effective: 10_000,
        activating: 0,
        deactivating: 10_000,
    };
    let second = StakeHistoryEntry {
        effective: 9_100,
        activating: 0,
        deactivating: 9_100,
    };
    set_clock_epoch(&mut svm, 602);
    populate_stake_history(&mut svm, [(600, first.clone()), (601, second.clone())]);

    let history = svm.get_sysvar::<StakeHistory>();
    assert_eq!(history.get(600), Some(&first));
    assert_eq!(history.get(601), Some(&second));
    assert_eq!(history.len(), 2);
}

#[test]
fn an_epoch_outside_the_schedule_is_absent() {
    let mut svm = LiteSVM::new();
    set_clock_epoch(&mut svm, 601);
    populate_stake_history(&mut svm, [(600, StakeHistoryEntry::with_effective(10_000))]);

    let history = svm.get_sysvar::<StakeHistory>();
    assert_eq!(history.get(601), None);
    assert_eq!(history.get(599), None);
}

#[test]
fn a_second_call_replaces_the_schedule() {
    let mut svm = LiteSVM::new();
    set_clock_epoch(&mut svm, 601);
    populate_stake_history(&mut svm, [(600, StakeHistoryEntry::with_effective(10_000))]);
    set_clock_epoch(&mut svm, 701);
    populate_stake_history(&mut svm, [(700, StakeHistoryEntry::with_effective(20_000))]);

    let history = svm.get_sysvar::<StakeHistory>();
    assert_eq!(history.get(600), None);
    assert_eq!(
        history.get(700),
        Some(&StakeHistoryEntry::with_effective(20_000))
    );
}

/// A hole in the epochs would make the offset-based read hand back a neighbour
/// under the missing epoch's name, so the schedule is rejected outright.
#[test]
#[should_panic(expected = "gap-free run")]
fn a_gap_in_the_epochs_is_rejected() {
    let mut svm = LiteSVM::new();
    set_clock_epoch(&mut svm, 603);
    populate_stake_history(
        &mut svm,
        [
            (600, StakeHistoryEntry::with_effective(10_000)),
            (602, StakeHistoryEntry::with_effective(9_000)),
        ],
    );
}

/// The clock and the history have to agree, because the disagreement is
/// invisible in the harness: `StakeHistory::get` answers from the account while
/// a program reading `StakeHistorySysvar` looks up `Clock.epoch - 1` and finds
/// zeroes.
#[test]
#[should_panic(expected = "Call set_clock_epoch(svm, 601)")]
fn a_clock_that_does_not_follow_the_run_is_rejected() {
    let mut svm = LiteSVM::new();
    set_clock_epoch(&mut svm, 900);

    populate_stake_history(&mut svm, [(600, StakeHistoryEntry::with_effective(10_000))]);
}
