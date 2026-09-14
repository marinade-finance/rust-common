//! A stake account written straight into a litesvm chain.

use borsh::BorshSerialize;
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
use solana_stake_interface::stake_flags::StakeFlags;
use solana_stake_interface::state::Authorized;
use solana_stake_interface::state::Delegation;
use solana_stake_interface::state::Lockup;
use solana_stake_interface::state::Meta;
use solana_stake_interface::state::Stake;
use solana_stake_interface::state::StakeStateV2;

/// `u64::MAX`, the `deactivation_epoch` of a delegation that is not winding down
/// — the sentinel the Stake Program itself writes there. [`StakeFixture::default`]
/// uses it, so a fixture is standing unless it says otherwise.
pub const NEVER: u64 = u64::MAX;

/// The state of a stake account, as the epochs a test cares about rather than as
/// bytes: one still cooling down, one that finished cooling down, one that was
/// never delegated.
#[derive(Debug, Clone, Copy)]
pub struct StakeFixture {
    pub staker: Address,
    pub withdrawer: Address,
    /// Delegated lamports. `None` writes an `Initialized` stake — authorities
    /// and no delegation, which is fully withdrawable without ever having
    /// deactivated.
    pub delegated: Option<u64>,
    pub activation_epoch: u64,
    /// [`NEVER`] for a delegation that is not winding down, which is what the
    /// Stake Program itself writes there.
    pub deactivation_epoch: u64,
    /// Lamports beyond the reserve and the delegation, as rewards would be.
    pub extra_lamports: u64,
    /// Where to write the account. `None` picks a fresh address.
    pub address: Option<Address>,
}

impl Default for StakeFixture {
    /// A standing, undelegated stake at fresh authorities — every epoch at its
    /// resting value (`deactivation_epoch` at [`NEVER`], not `0`, which would be
    /// a stake deactivated at genesis). Override the fields a test cares about
    /// with `..StakeFixture::default()`.
    fn default() -> Self {
        Self {
            staker: Address::new_unique(),
            withdrawer: Address::new_unique(),
            delegated: None,
            activation_epoch: 0,
            deactivation_epoch: NEVER,
            extra_lamports: 0,
            address: None,
        }
    }
}

/// Writes `fixture` into `svm` as a fresh stake account, and answers with the
/// address it went to.
///
/// Written into the chain rather than built through the Stake Program, because
/// what a test needs from a stake is usually its *epochs*, and reaching those
/// through `Delegate`/`Deactivate` would mean a vote account and epochs to wait
/// out. The bytes are the Stake Program's own — it deserializes exactly this in
/// every `Authorize`, `Split` and `Withdraw` — so a fixture that got the state
/// wrong fails those loudly rather than passing quietly.
///
/// The account carries the rent-exempt reserve for a `StakeStateV2`, plus the
/// delegation, plus `extra_lamports`; `Meta.rent_exempt_reserve` names that same
/// reserve, which is the number `Withdraw` and `Split` size against.
pub fn write_stake_account(svm: &mut LiteSVM, fixture: StakeFixture) -> Address {
    let reserve = svm.minimum_balance_for_rent_exemption(StakeStateV2::size_of());
    let meta = meta(reserve, fixture.staker, fixture.withdrawer);

    let state = match fixture.delegated {
        None => StakeStateV2::Initialized(meta),
        Some(delegated) => StakeStateV2::Stake(
            meta,
            Stake {
                delegation: Delegation {
                    // Any address. Only `Delegate` reads the vote account, and
                    // nothing about a written fixture delegates.
                    voter_pubkey: Address::new_unique(),
                    stake: delegated,
                    activation_epoch: fixture.activation_epoch,
                    deactivation_epoch: fixture.deactivation_epoch,
                    ..Delegation::default()
                },
                credits_observed: 0,
            },
            StakeFlags::empty(),
        ),
    };

    let address = fixture.address.unwrap_or_else(Address::new_unique);
    svm.set_account(
        address,
        Account {
            lamports: reserve + fixture.delegated.unwrap_or(0) + fixture.extra_lamports,
            data: serialized(&state),
            owner: solana_stake_interface::program::ID,
            executable: false,
            rent_epoch: 0,
        },
    )
    .expect("litesvm refused a stake account fixture");
    address
}

/// A `StakeStateV2` is allocated at [`StakeStateV2::size_of`] whatever variant it
/// holds, and neither variant this writes fills it — an `Initialized` serializes
/// to 124 bytes and a `Stake` to 197. The Stake Program reads the state by
/// offset out of a fixed-size account, so the remainder is zero-padded rather
/// than left short.
fn serialized(state: &StakeStateV2) -> Vec<u8> {
    let mut data = Vec::with_capacity(StakeStateV2::size_of());
    state
        .serialize(&mut data)
        .expect("a StakeStateV2 failed to serialize into a Vec");
    data.resize(StakeStateV2::size_of(), 0);
    data
}

/// `rent_exempt_reserve` is deprecated in favour of reading the `Rent` sysvar,
/// but a fixture that writes the state has to put the number in it: the Stake
/// Program reads the reserve back out of the account it is holding, not out of
/// `Rent`.
#[allow(
    deprecated,
    reason = "a written stake state has to carry its own reserve"
)]
fn meta(rent_exempt_reserve: u64, staker: Address, withdrawer: Address) -> Meta {
    Meta {
        rent_exempt_reserve,
        authorized: Authorized { staker, withdrawer },
        // Zeroed: a stake under a lockup cannot have its withdrawer handed over
        // without the custodian signing, so no fixture wants one by default.
        lockup: Lockup::default(),
    }
}

#[cfg(test)]
#[path = "stake_test.rs"]
mod stake_test;
