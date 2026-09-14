use litesvm::LiteSVM;
use solana_clock::Clock;

use crate::clock::set_clock_epoch;

/// A large start epoch, the kind a consumer's harness picks so that a dense
/// 512-entry stake history reads as long since cooled down. Matches the constant
/// the TypeScript harness starts tests in, so the two stay comparable.
const TYPESCRIPT_START_EPOCH: u64 = 600;

/// Both fields, because a caller that only set `epoch` would leave the clock in a
/// state no cluster is in.
#[test]
fn the_epoch_and_the_leader_schedule_epoch_both_move() {
    let mut svm = LiteSVM::new();
    set_clock_epoch(&mut svm, TYPESCRIPT_START_EPOCH);

    let clock = svm.get_sysvar::<Clock>();
    assert_eq!(clock.epoch, TYPESCRIPT_START_EPOCH);
    assert_eq!(clock.leader_schedule_epoch, TYPESCRIPT_START_EPOCH + 1);
    assert_eq!(clock.leader_schedule_epoch, 601);
}

/// The documented rejection: `leader_schedule_epoch` would wrap to zero, which
/// reads as a cluster that has scheduled nothing.
#[test]
#[should_panic(expected = "no next leader schedule epoch")]
fn the_last_epoch_has_no_leader_schedule_epoch() {
    let mut svm = LiteSVM::new();

    set_clock_epoch(&mut svm, u64::MAX);
}

/// Setting the epoch twice lands on the second one, and the slot the chain was
/// on is not part of what this touches.
#[test]
fn the_epoch_can_be_moved_again_without_touching_the_slot() {
    let mut svm = LiteSVM::new();
    let slot = svm.get_sysvar::<Clock>().slot;

    set_clock_epoch(&mut svm, TYPESCRIPT_START_EPOCH);
    set_clock_epoch(&mut svm, TYPESCRIPT_START_EPOCH + 5);

    let clock = svm.get_sysvar::<Clock>();
    assert_eq!(clock.epoch, 605);
    assert_eq!(clock.leader_schedule_epoch, 606);
    assert_eq!(clock.slot, slot);
}
