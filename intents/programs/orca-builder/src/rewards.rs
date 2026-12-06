//! The rewards that a collect pays. A collect takes each initialized reward that the position owes,
//! or that still emits while the position holds liquidity. A decrease updates what the position
//! owes, so a collect after the last decrease takes every reward, and the position can close.
//!
//! Round 1 asks for each reward's mint, whose owner names its token program. Round 2 asks for the
//! owner's token account of each reward, which the collect creates when it is missing.

use alloc::vec::Vec;

use pinocchio::account::AccountView;
use pinocchio::address::Address;
use sdp_intents_builder::account::read;
use sdp_intents_builder::programs::{MEMO, TOKEN, TOKEN_2022};
use sdp_intents_builder::{Build, BuildError, Meta};

use crate::held::Held;
use crate::refusal::{Refusal, Stop};
use crate::whirlpool::{WhirlpoolRewardV1, WhirlpoolV1};
use crate::WHIRLPOOL_PROGRAM;

/// `sha256("global:collect_reward_v2")[..8]`.
pub const COLLECT_REWARD_V2: [u8; 8] = [177, 107, 37, 180, 160, 19, 49, 209];

/// The borsh `None` of `remaining_accounts_info`.
const NO_REMAINING_ACCOUNTS: u8 = 0;

/// A reward of the pool at `index` that the collect pays to the owner's `account`.
pub struct RewardClaim<'a> {
    pub index: u8,
    pub mint: Address,
    pub vault: Address,
    pub token_program: Address,
    pub owner_account: Address,
    pub account: &'a AccountView,
}

/// A reward of the pool at `index` that the position owes, or may owe after its update.
struct OwedReward {
    index: u8,
    mint: Address,
    vault: Address,
}

fn owed_rewards(held: &Held<'_>) -> Result<Vec<OwedReward>, Stop> {
    let pool = read::<WhirlpoolV1>(held.pool_view).ok_or(Refusal::NotAWhirlpool)?;
    let holds_liquidity = held.position.liquidity() > 0;
    let owed = |reward: &WhirlpoolRewardV1, index: u8| {
        reward.initialized()
            && (held.position.reward_owed(usize::from(index)) > 0 || (holds_liquidity && reward.emits()))
    };

    Ok(pool
        .reward_infos
        .iter()
        .zip(0u8..)
        .filter(|(reward, index)| owed(reward, *index))
        .map(|(reward, index)| OwedReward { index, mint: reward.mint(), vault: reward.vault() })
        .collect())
}

/// The rewards to pay, or `None` while the build asks for the mints or the owner's accounts.
pub fn reward_claims<'a>(build: &mut Build<'a>, held: &Held<'_>) -> Result<Option<Vec<RewardClaim<'a>>>, Stop> {
    let rewards = owed_rewards(held)?;
    let mints: Vec<Address> = rewards.iter().map(|reward| reward.mint).collect();

    let Some(mint_views) = build.require_accounts(&mints)? else {
        return Ok(None);
    };

    let programs = mint_views
        .iter()
        .map(|mint| [TOKEN, TOKEN_2022].into_iter().find(|program| mint.owned_by(program)))
        .collect::<Option<Vec<Address>>>()
        .ok_or(Refusal::UnsupportedTokenProgram)?;
    let owner_accounts = rewards
        .iter()
        .zip(&programs)
        .map(|(reward, program)| build.associated_token_address(&held.owner, &reward.mint, program))
        .collect::<Result<Vec<Address>, BuildError>>()?;

    let Some(account_views) = build.require_accounts(&owner_accounts)? else {
        return Ok(None);
    };

    let claims = rewards.into_iter().zip(programs).zip(owner_accounts).zip(account_views);

    Ok(Some(
        claims
            .map(|(((reward, token_program), owner_account), account)| RewardClaim {
                index: reward.index,
                mint: reward.mint,
                vault: reward.vault,
                token_program,
                owner_account,
                account,
            })
            .collect(),
    ))
}

/// Creates the owner's account of the reward when it is missing, then `collect_reward_v2`.
pub fn claim_reward(build: &mut Build<'_>, held: &Held<'_>, claim: &RewardClaim<'_>) -> Result<(), BuildError> {
    build.ensure_associated_token_account(claim.account, &held.owner, &claim.mint, &claim.token_program)?;

    let metas = [
        Meta::readonly(&held.pool_address),
        Meta::signer(&held.owner),
        Meta::writable(&held.position_address),
        Meta::readonly(&held.position_token_account),
        Meta::writable(&claim.owner_account),
        Meta::readonly(&claim.mint),
        Meta::writable(&claim.vault),
        Meta::readonly(&claim.token_program),
        Meta::readonly(&MEMO),
    ];
    let data = [&COLLECT_REWARD_V2[..], &[claim.index], &[NO_REMAINING_ACCOUNTS]].concat();

    build.instruction(&WHIRLPOOL_PROGRAM, &metas, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_discriminator_is_anchors_instruction_discriminator() {
        let hash = solana_sha256_hasher::hash(b"global:collect_reward_v2").to_bytes();

        assert_eq!(hash[..8], COLLECT_REWARD_V2);
    }
}
