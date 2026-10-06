//! The 3.x half of the ground truth `marinade-solana-2x/tests/stake_layout.rs`
//! carries for the 2.x band. `filters.rs` turns the same offsets into live
//! `getProgramAccounts` memcmp filters on both, and a band whose layout drifted
//! would return an empty page rather than an error, so each band confirms its
//! own bytes.
//!
//! The band is a dev-dependency, not a runtime. `solana-stake-interface` 2.0 is
//! the release sharing this crate's `solana-pubkey` 3.x pin, and the `rpc`
//! feature's tree already carries it.

use marinade_solana_utils::stake_offset::{STAKE_AUTHORITY, STATE_LEN, WITHDRAW_AUTHORITY};
use solana_pubkey::Pubkey;
use solana_stake_interface::state::{Authorized, Lockup, Meta, StakeStateV2};

fn initialized(staker: Pubkey, withdrawer: Pubkey) -> StakeStateV2 {
    StakeStateV2::Initialized(Meta {
        rent_exempt_reserve: 2_282_880,
        authorized: Authorized { staker, withdrawer },
        lockup: Lockup::default(),
    })
}

#[test]
fn state_len_matches_the_serialized_stake_account_size() {
    assert_eq!(StakeStateV2::size_of(), STATE_LEN);
}

#[test]
fn the_authorities_sit_at_the_published_offsets() {
    let staker = Pubkey::new_from_array([0x11; 32]);
    let withdrawer = Pubkey::new_from_array([0x22; 32]);
    let bytes = borsh::to_vec(&initialized(staker, withdrawer)).expect("serialize StakeStateV2");

    assert_eq!(
        &bytes[STAKE_AUTHORITY..STAKE_AUTHORITY + 32],
        &staker.to_bytes()
    );
    assert_eq!(
        &bytes[WITHDRAW_AUTHORITY..WITHDRAW_AUTHORITY + 32],
        &withdrawer.to_bytes()
    );
}
