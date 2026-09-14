//! Ground truth for `marinade_solana_utils::stake_offset`: serialize a real
//! `StakeStateV2` and confirm the published offsets and length match the byte
//! layout the Stake Program itself reads. A green run here catches Solana stake
//! layout drift for the whole workspace — the offsets crate names no Solana type,
//! so it cannot check itself.

use borsh::BorshSerialize;
use marinade_solana_utils::stake_offset::{STAKE_AUTHORITY, STATE_LEN, WITHDRAW_AUTHORITY};
use solana_address::Address;
use solana_stake_interface::state::{Authorized, Lockup, Meta, StakeStateV2};

fn serialized(state: &StakeStateV2) -> Vec<u8> {
    let mut data = Vec::new();
    state.serialize(&mut data).expect("serialize StakeStateV2");
    data
}

#[allow(
    deprecated,
    reason = "a serialized stake state carries its own reserve"
)]
fn initialized(staker: Address, withdrawer: Address) -> StakeStateV2 {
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
    let staker = Address::new_from_array([0x11; 32]);
    let withdrawer = Address::new_from_array([0x22; 32]);
    let bytes = serialized(&initialized(staker, withdrawer));

    assert_eq!(
        &bytes[STAKE_AUTHORITY..STAKE_AUTHORITY + 32],
        &staker.to_bytes()
    );
    assert_eq!(
        &bytes[WITHDRAW_AUTHORITY..WITHDRAW_AUTHORITY + 32],
        &withdrawer.to_bytes()
    );
}
