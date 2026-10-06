//! This file is kept identical in `marinade-solana-2x` and
//! `marinade-solana-3x`. Each crate takes one band, and the types here are that
//! band's `solana-pubkey` and filter types.
//!
//! A `#[path]` include across the two would resolve, since nothing here is
//! published and a git-dependency consumer checks out the whole repository. The
//! copy is a choice: two files that each read straight down are easier to
//! follow than one file compiled twice under different types. That stops being
//! worth it at a third copy for a 4.0 band, so share it then. Until someone
//! does, mirror every edit between the two.

use marinade_solana_utils::stake_offset;
use solana_pubkey::Pubkey;
use solana_rpc_client_api::filter::{Memcmp, MemcmpEncodedBytes, RpcFilterType};

/// Builds the `offset`+`memcmp` filters that find stake accounts by authority.
/// It does not fetch anything.
///
/// Doing no IO is the point: the same filters drive a `getProgramAccounts` call
/// and a `program_subscribe`, and a helper that ran the query could only serve
/// the first. Add a size bound before the query to keep the scan to
/// stake-account-sized accounts:
/// `filters.push(RpcFilterType::DataSize(stake_offset::STATE_LEN as u64))`.
///
/// Passing `None` for both gives back an empty vec, and there is no error
/// channel. The empty case is the superset a caller can narrow: pass `Some` for
/// the withdrawer and you never see it, whereas the other direction could not
/// be arranged. Refusing the both-absent case belongs with the fetch, where an
/// unfiltered scan pulls every stake account on the cluster, not with a helper
/// that performs no IO.
///
/// `MemcmpEncodedBytes::Base58(pubkey.to_string())` and
/// `Memcmp::new_base58_encoded(offset, &pubkey.to_bytes())` build the same
/// variant carrying the same string, so which one you pick is invisible on the
/// wire.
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
