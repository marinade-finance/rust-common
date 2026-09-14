use marinade_solana_utils::stake_offset;
use solana_pubkey::Pubkey;
use solana_rpc_client_api::filter::{Memcmp, RpcFilterType};

use crate::filters::stake_by_authority_filters;

const STAKER: Pubkey = Pubkey::new_from_array([3u8; 32]);
const WITHDRAWER: Pubkey = Pubkey::new_from_array([5u8; 32]);

fn wire_form(filters: &[RpcFilterType]) -> serde_json::Value {
    serde_json::to_value(filters).unwrap()
}

/// The empty case is the contract: it is what makes this a superset of the
/// narrower forms, so nothing here refuses it.
#[test]
fn no_authority_yields_no_filters() {
    assert!(stake_by_authority_filters(None, None).is_empty());
}

#[test]
fn the_staker_filter_sits_at_the_staker_offset() {
    let filters = stake_by_authority_filters(Some(&STAKER), None);

    assert_eq!(filters.len(), 1);
    assert_eq!(
        wire_form(&filters)[0]["memcmp"]["offset"],
        serde_json::json!(stake_offset::STAKE_AUTHORITY)
    );
    assert_eq!(
        wire_form(&filters)[0]["memcmp"]["bytes"],
        serde_json::json!(STAKER.to_string())
    );
}

#[test]
fn the_withdrawer_filter_sits_at_the_withdrawer_offset() {
    let filters = stake_by_authority_filters(None, Some(&WITHDRAWER));

    assert_eq!(filters.len(), 1);
    assert_eq!(
        wire_form(&filters)[0]["memcmp"]["offset"],
        serde_json::json!(stake_offset::WITHDRAW_AUTHORITY)
    );
}

#[test]
fn both_authorities_yield_the_staker_first() {
    let filters = stake_by_authority_filters(Some(&STAKER), Some(&WITHDRAWER));
    let wire = wire_form(&filters);

    assert_eq!(filters.len(), 2);
    assert_eq!(
        wire[0]["memcmp"]["offset"],
        serde_json::json!(stake_offset::STAKE_AUTHORITY)
    );
    assert_eq!(
        wire[1]["memcmp"]["offset"],
        serde_json::json!(stake_offset::WITHDRAW_AUTHORITY)
    );
}

/// The two spellings are the same bytes on the wire, which is why picking one
/// costs the other nothing.
#[test]
fn the_two_spellings_agree_on_the_wire() {
    let ours = stake_by_authority_filters(Some(&STAKER), None);
    let theirs = vec![RpcFilterType::Memcmp(Memcmp::new_base58_encoded(
        stake_offset::STAKE_AUTHORITY,
        &STAKER.to_bytes(),
    ))];

    assert_eq!(wire_form(&ours), wire_form(&theirs));
}
