use borsh::BorshDeserialize;
use litesvm::LiteSVM;
use solana_address::Address;
use solana_stake_interface::stake_flags::StakeFlags;
use solana_stake_interface::state::StakeStateV2;

use crate::stake::{NEVER, StakeFixture, write_stake_account};

/// `STAKE_STATE_LEN` in the `@marinade.finance/litesvm-utils` TypeScript harness,
/// and what `svm.minimumBalanceForRentExemption(STAKE_STATE_LEN)` answers there.
/// The parity bar for this crate is that harness, so both numbers are stated
/// rather than re-derived.
const TYPESCRIPT_STATE_LEN: usize = 200;
const TYPESCRIPT_RESERVE: u64 = 2_282_880;

fn fixture() -> StakeFixture {
    StakeFixture {
        delegated: Some(10_000_000_000),
        activation_epoch: 11,
        deactivation_epoch: 22,
        ..StakeFixture::default()
    }
}

fn read_state(svm: &LiteSVM, address: &Address) -> StakeStateV2 {
    let account = svm.get_account(address).expect("no account was written");
    StakeStateV2::deserialize(&mut &account.data[..]).expect("the written state does not decode")
}

/// Every field the fixture names, back off the chain through the stake crate's
/// own deserializer. That is the assertion that would catch a builder putting
/// the activation epoch where the deactivation epoch goes.
#[allow(deprecated, reason = "the written reserve is part of the round trip")]
#[test]
fn a_delegated_stake_round_trips() {
    let mut svm = LiteSVM::new();
    let fixture = fixture();
    let address = write_stake_account(&mut svm, fixture);

    let StakeStateV2::Stake(meta, stake, flags) = read_state(&svm, &address) else {
        panic!("a delegated fixture wrote something that is not a Stake");
    };
    assert_eq!(meta.authorized.staker, fixture.staker);
    assert_eq!(meta.authorized.withdrawer, fixture.withdrawer);
    assert_eq!(meta.rent_exempt_reserve, TYPESCRIPT_RESERVE);
    assert_eq!(
        meta.lockup,
        solana_stake_interface::state::Lockup::default()
    );
    assert_eq!(stake.delegation.stake, fixture.delegated.unwrap());
    assert_eq!(stake.delegation.activation_epoch, fixture.activation_epoch);
    assert_eq!(
        stake.delegation.deactivation_epoch,
        fixture.deactivation_epoch
    );
    assert_eq!(stake.credits_observed, 0);
    assert_eq!(flags, StakeFlags::empty());
}

/// No delegation at all: authorities and nothing else, which is withdrawable
/// without ever having deactivated.
#[test]
fn an_undelegated_stake_round_trips_as_initialized() {
    let mut svm = LiteSVM::new();
    let fixture = StakeFixture {
        delegated: None,
        ..fixture()
    };
    let address = write_stake_account(&mut svm, fixture);

    let StakeStateV2::Initialized(meta) = read_state(&svm, &address) else {
        panic!("an undelegated fixture wrote something that is not Initialized");
    };
    assert_eq!(meta.authorized.staker, fixture.staker);
    assert_eq!(meta.authorized.withdrawer, fixture.withdrawer);
}

/// The sentinel a standing delegation carries, which is an epoch number and not
/// an `Option`, so it has to survive the round trip as one.
#[test]
fn a_standing_delegation_keeps_the_never_sentinel() {
    let mut svm = LiteSVM::new();
    let address = write_stake_account(
        &mut svm,
        StakeFixture {
            deactivation_epoch: NEVER,
            ..fixture()
        },
    );

    let state = read_state(&svm, &address);
    assert_eq!(state.delegation().unwrap().deactivation_epoch, u64::MAX);
}

/// The account itself, against the numbers `writeStakeAccount` produces in the
/// TypeScript harness for the same fixture: the reserve plus the delegation plus
/// the extra, owned by the stake program, in a `STAKE_STATE_LEN` account.
#[test]
fn the_account_matches_the_typescript_harness() {
    let mut svm = LiteSVM::new();
    assert_eq!(
        svm.minimum_balance_for_rent_exemption(StakeStateV2::size_of()),
        TYPESCRIPT_RESERVE
    );
    assert_eq!(StakeStateV2::size_of(), TYPESCRIPT_STATE_LEN);

    let fixture = StakeFixture {
        extra_lamports: 7,
        ..fixture()
    };
    let address = write_stake_account(&mut svm, fixture);
    let account = svm.get_account(&address).expect("no account was written");

    assert_eq!(
        account.lamports,
        TYPESCRIPT_RESERVE + fixture.delegated.unwrap() + 7
    );
    assert_eq!(account.owner, solana_stake_interface::program::ID);
    assert_eq!(account.data.len(), TYPESCRIPT_STATE_LEN);
    assert!(!account.executable);
}

/// `marinade-solana-utils`'s published reserve has no Solana crate to check
/// itself against; this is where it meets one, against the same real value
/// `TYPESCRIPT_RESERVE` above is checked against.
#[test]
fn the_published_reserve_constant_matches_the_real_rent_exemption() {
    let svm = LiteSVM::new();
    assert_eq!(
        marinade_solana_utils::STAKE_ACCOUNT_RENT_EXEMPT_LAMPORTS,
        svm.minimum_balance_for_rent_exemption(StakeStateV2::size_of())
    );
}

/// The rate the TypeScript harness writes at offset 180, which the stake crate's
/// `Delegation::default()` is what supplies here. It is the legacy 25% and the
/// Stake Program stopped reading it, but a fixture that wrote a different number
/// would no longer be the same account the harness produces.
#[allow(deprecated, reason = "the rate is part of the encoding, dead or not")]
#[test]
fn the_delegation_carries_the_legacy_cooldown_rate() {
    let mut svm = LiteSVM::new();
    let address = write_stake_account(&mut svm, fixture());

    let state = read_state(&svm, &address);
    assert_eq!(state.delegation().unwrap().warmup_cooldown_rate, 0.25);
}

/// The documented rejection: the balance would wrap, and the fixture would hand
/// a test a stake account holding less than its own rent-exempt reserve.
#[test]
#[should_panic(expected = "exceed u64")]
fn a_balance_past_u64_is_rejected() {
    let mut svm = LiteSVM::new();

    write_stake_account(
        &mut svm,
        StakeFixture {
            delegated: Some(u64::MAX),
            extra_lamports: 1,
            ..StakeFixture::default()
        },
    );
}

/// The same rejection reached through `extra_lamports` instead of `delegated`:
/// the first `checked_add` succeeds and the second one is what catches this.
#[test]
#[should_panic(expected = "exceed u64")]
fn a_balance_past_u64_via_extra_lamports_is_rejected() {
    let mut svm = LiteSVM::new();

    write_stake_account(
        &mut svm,
        StakeFixture {
            delegated: Some(0),
            extra_lamports: u64::MAX,
            ..StakeFixture::default()
        },
    );
}
