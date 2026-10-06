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

/// The `deactivation_epoch` sentinel the Stake Program itself writes for a
/// delegation that is not winding down.
pub const NEVER: u64 = u64::MAX;

/// A stake account stated as the epochs a test cares about rather than as bytes.
#[derive(Debug, Clone, Copy)]
pub struct StakeFixture {
    pub staker: Address,
    pub withdrawer: Address,
    /// `None` writes an `Initialized` stake: authorities, no delegation, and
    /// fully withdrawable without ever having deactivated.
    pub delegated: Option<u64>,
    pub activation_epoch: u64,
    pub deactivation_epoch: u64,
    /// Lamports beyond the reserve and the delegation, as rewards would be.
    pub extra_lamports: u64,
    /// Where to write the account. `None` picks a fresh address.
    pub address: Option<Address>,
}

impl Default for StakeFixture {
    /// Standing and undelegated: `deactivation_epoch` rests at [`NEVER`], not at
    /// `0`, which would be a stake deactivated at genesis.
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

/// Writes `fixture` into `svm` as a fresh stake account, answering with its
/// address.
///
/// Written into the chain rather than built through the Stake Program, because
/// what a test needs from a stake is its epochs and reaching those through
/// `Delegate`/`Deactivate` would mean a vote account and epochs to wait out. The
/// bytes are the Stake Program's own, so a fixture that got the state wrong
/// fails `Authorize`/`Split`/`Withdraw` loudly rather than passing quietly.
pub fn write_stake_account(svm: &mut LiteSVM, fixture: StakeFixture) -> Address {
    let reserve = svm.minimum_balance_for_rent_exemption(StakeStateV2::size_of());
    let meta = meta(reserve, fixture.staker, fixture.withdrawer);

    let state = match fixture.delegated {
        None => StakeStateV2::Initialized(meta),
        Some(delegated) => StakeStateV2::Stake(
            meta,
            Stake {
                delegation: Delegation {
                    // Any address: only `Delegate` reads it, and this writes.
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
            lamports: reserve
                .checked_add(fixture.delegated.unwrap_or(0))
                .and_then(|held| held.checked_add(fixture.extra_lamports))
                .expect("the reserve, the delegation and the extra exceed u64"),
            data: serialized(&state),
            owner: solana_stake_interface::program::ID,
            executable: false,
            rent_epoch: 0,
        },
    )
    .expect("litesvm refused a stake account fixture");
    address
}

/// The Stake Program reads the state by offset out of a fixed-size account, so a
/// variant that serializes short of [`StakeStateV2::size_of`] is zero-padded.
fn serialized(state: &StakeStateV2) -> Vec<u8> {
    let mut data = Vec::with_capacity(StakeStateV2::size_of());
    state
        .serialize(&mut data)
        .expect("a StakeStateV2 failed to serialize into a Vec");
    data.resize(StakeStateV2::size_of(), 0);
    data
}

/// The Stake Program reads the reserve out of the account it holds, not `Rent`.
#[allow(
    deprecated,
    reason = "a written stake state has to carry its own reserve"
)]
fn meta(rent_exempt_reserve: u64, staker: Address, withdrawer: Address) -> Meta {
    Meta {
        rent_exempt_reserve,
        authorized: Authorized { staker, withdrawer },
        // Zeroed: a lockup needs the custodian to sign a withdrawer handover.
        lockup: Lockup::default(),
    }
}

#[cfg(test)]
#[path = "stake_test.rs"]
mod stake_test;
