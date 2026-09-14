use crate::{STAKE_ACCOUNT_RENT_EXEMPT_LAMPORTS, STAKE_MINIMUM_DELEGATION_LAMPORTS};

const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

#[test]
fn the_constants_carry_their_documented_values() {
    assert_eq!(STAKE_ACCOUNT_RENT_EXEMPT_LAMPORTS, 2_282_880);
    assert_eq!(STAKE_MINIMUM_DELEGATION_LAMPORTS, LAMPORTS_PER_SOL);
}

/// What the rent constant is used for org-wide: a stake account has to hold its
/// reserve *on top of* whatever it delegates, so the reserve is never the
/// spendable part of a balance.
#[test]
fn a_delegatable_account_needs_the_reserve_on_top_of_the_minimum() {
    let minimum_funded = STAKE_ACCOUNT_RENT_EXEMPT_LAMPORTS + STAKE_MINIMUM_DELEGATION_LAMPORTS;

    assert!(minimum_funded > STAKE_MINIMUM_DELEGATION_LAMPORTS);
    assert_eq!(
        minimum_funded - STAKE_ACCOUNT_RENT_EXEMPT_LAMPORTS,
        STAKE_MINIMUM_DELEGATION_LAMPORTS
    );
}
