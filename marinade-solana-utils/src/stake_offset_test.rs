use crate::stake_offset::{STAKE_AUTHORITY, STATE_LEN, WITHDRAW_AUTHORITY};

/// A serialized `StakeStateV2::Initialized`: the 4-byte enum tag, the 8-byte
/// `rent_exempt_reserve`, then the two 32-byte authorities, in a `STATE_LEN`
/// account.
fn serialized_stake_account(staker: [u8; 32], withdrawer: [u8; 32]) -> Vec<u8> {
    let mut data = vec![0u8; STATE_LEN];
    data[0..4].copy_from_slice(&1u32.to_le_bytes());
    data[4..12].copy_from_slice(&2_282_880u64.to_le_bytes());
    data[12..44].copy_from_slice(&staker);
    data[44..76].copy_from_slice(&withdrawer);
    data
}

#[test]
fn the_offsets_select_the_two_authorities() {
    let staker = [7u8; 32];
    let withdrawer = [9u8; 32];
    let data = serialized_stake_account(staker, withdrawer);

    assert_eq!(&data[STAKE_AUTHORITY..STAKE_AUTHORITY + 32], &staker);
    assert_eq!(
        &data[WITHDRAW_AUTHORITY..WITHDRAW_AUTHORITY + 32],
        &withdrawer
    );
}

/// The withdrawer sits one pubkey past the staker, which is the arithmetic the
/// offsets encode (`WITHDRAW_AUTHORITY == STAKE_AUTHORITY + 32`).
#[test]
fn the_withdrawer_follows_the_staker_by_one_pubkey() {
    assert_eq!(WITHDRAW_AUTHORITY, STAKE_AUTHORITY + 32);
}

/// `STATE_LEN` is what a `DataSize` filter asks the cluster for, so both
/// authority reads have to land inside an account of that size.
#[test]
fn both_authorities_fit_inside_a_stake_account() {
    let data = serialized_stake_account([1u8; 32], [2u8; 32]);

    assert_eq!(data.len(), STATE_LEN);
    assert!(data.get(STAKE_AUTHORITY..STAKE_AUTHORITY + 32).is_some());
    assert!(
        data.get(WITHDRAW_AUTHORITY..WITHDRAW_AUTHORITY + 32)
            .is_some()
    );
}
