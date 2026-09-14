//! This file is deliberately identical in `marinade-solana-2x` and
//! `marinade-solana-3x`, because a crate cannot depend on both Solana majors
//! and each band needs its own `solana-pubkey`.
//!
//! A `#[path]` include across the two would in fact resolve — nothing here is
//! published, and a git-dependency consumer checks out the whole repository —
//! so the copy is a choice: two files that each read straight down beat one
//! file compiled twice under different types. Copy it a third time for a 4.0
//! band and that trade stops holding; share it then, and mirror any edit
//! between the two until someone does.

use marinade_solana_utils::stake_offset;
use solana_pubkey::Pubkey;
use solana_rpc_client_api::filter::{Memcmp, MemcmpEncodedBytes, RpcFilterType};

/// The `offset`+`memcmp` construction for finding stake accounts by authority,
/// and nothing else — no fetch.
///
/// It performs no IO on purpose: the same filters drive a `getProgramAccounts`
/// call and a `program_subscribe`, and a helper that ran the query could serve
/// only the first. Add a size bound before the query —
/// `filters.push(RpcFilterType::DataSize(stake_offset::STATE_LEN as u64))` — to
/// bound the scan to stake-account-sized accounts.
///
/// **Both `None` yields an empty vec, and there is no error channel.** The empty
/// case is the superset: a caller that requires a withdrawer passes `Some` and
/// never sees it, while the reverse could not be arranged. Refusing the
/// both-absent case belongs with the fetch — an unfiltered scan pulls every
/// stake account on the cluster — not with a helper that performs no IO.
///
/// `MemcmpEncodedBytes::Base58(pubkey.to_string())` and
/// `Memcmp::new_base58_encoded(offset, &pubkey.to_bytes())` build the identical
/// variant carrying the identical string, so the choice between them is
/// invisible on the wire.
pub fn stake_by_authority_filters(
    staker: Option<&Pubkey>,
    withdrawer: Option<&Pubkey>,
) -> Vec<RpcFilterType> {
    let mut filters = Vec::new();

    if let Some(staker) = staker {
        filters.push(RpcFilterType::Memcmp(Memcmp::new(
            stake_offset::STAKE_AUTHORITY,
            MemcmpEncodedBytes::Base58(staker.to_string()),
        )));
    }

    if let Some(withdrawer) = withdrawer {
        filters.push(RpcFilterType::Memcmp(Memcmp::new(
            stake_offset::WITHDRAW_AUTHORITY,
            MemcmpEncodedBytes::Base58(withdrawer.to_string()),
        )));
    }

    filters
}
