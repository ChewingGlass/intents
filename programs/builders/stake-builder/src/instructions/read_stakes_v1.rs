//! `read_stakes_v1`: the owner's delegated stake accounts at its stake seeds, for the `stake.list`
//! read interface. It builds no instructions. It reads every seed that `build_delegate_v1` can
//! allocate, so a delegation is always in the list.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::{data, AddressOnly, ProgramAccount};
use intents_builder::outputs;
use intents_builder::Build;
use pinocchio::account::AccountView;
use pinocchio::sysvars::clock::Clock;
use pinocchio::sysvars::Sysvar;
use solana_stake_interface::state::Delegation;
use solana_stake_interface::sysvar::stake_history::StakeHistorySysvar;

use crate::instructions::build_delegate_v1::{seed, stake_account_at, SEED_COUNT};
use crate::refusal::{finish, Stop};
use crate::STAKE_PROGRAM;

/// `StakeStateV2::Stake`: the delegation's voter, stake, activation and deactivation epochs.
struct DelegatedStake;

impl ProgramAccount for DelegatedStake {
    const OWNER: Address = STAKE_PROGRAM;
    const DISCRIMINATOR: &'static [u8] = &2u32.to_le_bytes();
}

const VOTER: usize = 124;
const DELEGATED: usize = 156;
const ACTIVATION_EPOCH: usize = 164;
const DEACTIVATION_EPOCH: usize = 172;
/// The deactivation epoch of a stake that is not deactivating.
const NOT_DEACTIVATING: u64 = u64::MAX;
/// The first epoch of the current warmup and cooldown rate. The Stake program uses the rate for every
/// epoch.
const CURRENT_RATE_EPOCH: Option<u64> = Some(0);

#[derive(Accounts)]
pub struct ReadStakesV1 {
    pub owner: AddressOnly,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadStakesV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadStakesV1>, args: ReadStakesV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(read_stakes(&mut build, ctx.accounts.owner.address()), build)
}

/// A delegated stake account, as the outputs list it.
struct Delegated {
    account: Address,
    voter: [u8; 32],
    lamports: u64,
    status: &'static str,
}

outputs! {
    /// The outputs of `stake.list`.
    struct ListOutputs {
        accounts: Vec<Address>,
        validators: Vec<[u8; 32]>,
        amounts: Vec<u64>,
        statuses: Vec<&'static str>,
    }
}

fn read_stakes(build: &mut Build<'_>, owner: &Address) -> core::result::Result<(), Stop> {
    let seeds: Vec<_> = (0..SEED_COUNT).map(seed).collect();
    let addresses = seeds
        .iter()
        .map(|seed| stake_account_at(owner, seed).address())
        .collect::<core::result::Result<Vec<_>, _>>()?;

    let accounts = build.require_accounts(&addresses)?;

    let epoch = Clock::get()?.epoch;
    let delegated: Vec<Delegated> = accounts.iter().filter_map(|account| delegated(account, epoch)).collect();

    let outputs = ListOutputs {
        accounts: delegated.iter().map(|stake| stake.account).collect(),
        validators: delegated.iter().map(|stake| stake.voter).collect(),
        amounts: delegated.iter().map(|stake| stake.lamports).collect(),
        statuses: delegated.iter().map(|stake| stake.status).collect(),
    };

    Ok(build.outputs(&outputs)?)
}

/// The delegation in `account`, or `None` for an address with no delegated stake account.
fn delegated(account: &AccountView, epoch: u64) -> Option<Delegated> {
    let data = data::<DelegatedStake>(account)?;
    let field = |offset: usize| data.get(offset..).and_then(<[u8]>::first_chunk::<8>).copied().map(u64::from_le_bytes);
    let voter = data.get(VOTER..).and_then(<[u8]>::first_chunk::<32>).copied()?;
    let delegation = Delegation {
        voter_pubkey: voter.into(),
        stake: field(DELEGATED)?,
        activation_epoch: field(ACTIVATION_EPOCH)?,
        deactivation_epoch: field(DEACTIVATION_EPOCH)?,
        ..Delegation::default()
    };

    Some(Delegated {
        account: *account.address(),
        voter,
        lamports: delegation.stake,
        status: status(&delegation, epoch),
    })
}

/// The status of a delegation at `epoch`. The Stake program lets the owner withdraw the whole balance
/// of an account only when it is `inactive`.
fn status(delegation: &Delegation, epoch: u64) -> &'static str {
    let history = StakeHistorySysvar(epoch);
    let stake = delegation.stake_activating_and_deactivating_v2(epoch, &history, CURRENT_RATE_EPOCH);

    match (delegation.deactivation_epoch == NOT_DEACTIVATING, stake.activating, stake.effective) {
        (true, 0, _) => "active",
        (true, _, _) => "activating",
        (false, _, 0) => "inactive",
        (false, _, _) => "deactivating",
    }
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(ListOutputs::FIELDS, "chewing.glass/stake.list");
    }
}
