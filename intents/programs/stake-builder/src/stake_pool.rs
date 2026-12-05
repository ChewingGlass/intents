//! The accounts of the SPL stake pool program that a deposit reads, in the layout of
//! `spl-stake-pool` 2.0. Each account starts with a one-byte account type, not an Anchor
//! discriminator.

use bytemuck::{Pod, Zeroable};
use pinocchio::account::{AccountView, Ref};
use pinocchio::address::Address;
use pinocchio::error::ProgramError;

use crate::SPL_STAKE_POOL;

const STAKE_POOL_TYPE: u8 = 1;
const VALIDATOR_LIST_TYPE: u8 = 2;

/// The head of a `StakePool`, up to its last update epoch. The rest has fields of variable length.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct StakePoolHeadV1 {
    pub account_type: u8,
    pub manager: [u8; 32],
    pub staker: [u8; 32],
    pub stake_deposit_authority: [u8; 32],
    pub stake_withdraw_bump_seed: u8,
    pub validator_list: [u8; 32],
    pub reserve_stake: [u8; 32],
    pub pool_mint: [u8; 32],
    pub manager_fee_account: [u8; 32],
    pub token_program_id: [u8; 32],
    pub total_lamports: [u8; 8],
    pub pool_token_supply: [u8; 8],
    pub last_update_epoch: [u8; 8],
}

const _: () = assert!(core::mem::size_of::<StakePoolHeadV1>() == 282);
const _: () = assert!(core::mem::align_of::<StakePoolHeadV1>() == 1);
const _: () = assert!(core::mem::offset_of!(StakePoolHeadV1, validator_list) == 98);
const _: () = assert!(core::mem::offset_of!(StakePoolHeadV1, reserve_stake) == 130);
const _: () = assert!(core::mem::offset_of!(StakePoolHeadV1, pool_mint) == 162);
const _: () = assert!(core::mem::offset_of!(StakePoolHeadV1, manager_fee_account) == 194);
const _: () = assert!(core::mem::offset_of!(StakePoolHeadV1, token_program_id) == 226);
const _: () = assert!(core::mem::offset_of!(StakePoolHeadV1, last_update_epoch) == 274);

/// A `ValidatorList`'s header, with the entry count of the vector that follows it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ValidatorListHeaderV1 {
    pub account_type: u8,
    pub max_validators: [u8; 4],
    pub len: [u8; 4],
}

const _: () = assert!(core::mem::size_of::<ValidatorListHeaderV1>() == 9);
const _: () = assert!(core::mem::align_of::<ValidatorListHeaderV1>() == 1);

/// One `ValidatorStakeInfo` of a validator list.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ValidatorStakeInfoV1 {
    pub active_stake_lamports: [u8; 8],
    pub transient_stake_lamports: [u8; 8],
    pub last_update_epoch: [u8; 8],
    pub transient_seed_suffix: [u8; 8],
    pub unused: [u8; 4],
    pub validator_seed_suffix: [u8; 4],
    pub status: u8,
    pub vote_account_address: [u8; 32],
}

const _: () = assert!(core::mem::size_of::<ValidatorStakeInfoV1>() == 73);
const _: () = assert!(core::mem::align_of::<ValidatorStakeInfoV1>() == 1);
const _: () = assert!(core::mem::offset_of!(ValidatorStakeInfoV1, transient_seed_suffix) == 24);
const _: () = assert!(core::mem::offset_of!(ValidatorStakeInfoV1, validator_seed_suffix) == 36);
const _: () = assert!(core::mem::offset_of!(ValidatorStakeInfoV1, vote_account_address) == 41);

impl StakePoolHeadV1 {
    pub fn validator_list(&self) -> Address {
        Address::new_from_array(self.validator_list)
    }

    pub fn reserve(&self) -> Address {
        Address::new_from_array(self.reserve_stake)
    }

    pub fn pool_mint(&self) -> Address {
        Address::new_from_array(self.pool_mint)
    }

    pub fn manager_fee_account(&self) -> Address {
        Address::new_from_array(self.manager_fee_account)
    }

    pub fn token_program(&self) -> Address {
        Address::new_from_array(self.token_program_id)
    }

    pub fn last_update_epoch(&self) -> u64 {
        u64::from_le_bytes(self.last_update_epoch)
    }
}

impl ValidatorStakeInfoV1 {
    /// The last seed of the validator stake account, which a zero suffix leaves out.
    pub fn validator_seed(&self) -> Option<&[u8; 4]> {
        (self.validator_seed_suffix != [0; 4]).then_some(&self.validator_seed_suffix)
    }
}

/// The head of `pool`, read in place. The stake pool program must own it.
pub fn read_pool(pool: &AccountView) -> Result<Ref<'_, StakePoolHeadV1>, ProgramError> {
    if !pool.owned_by(&SPL_STAKE_POOL) {
        return Err(ProgramError::InvalidAccountOwner);
    }

    Ref::filter_map(pool.try_borrow()?, |data| {
        data.get(..core::mem::size_of::<StakePoolHeadV1>())
            .and_then(|bytes| bytemuck::try_from_bytes::<StakePoolHeadV1>(bytes).ok())
            .filter(|head| head.account_type == STAKE_POOL_TYPE)
    })
    .map_err(|_| ProgramError::InvalidAccountData)
}

/// The entries in use of a validator list's `data`.
pub fn validator_entries(data: &[u8]) -> Result<&[ValidatorStakeInfoV1], ProgramError> {
    let (header, entries) = data
        .split_first_chunk::<{ core::mem::size_of::<ValidatorListHeaderV1>() }>()
        .ok_or(ProgramError::InvalidAccountData)?;
    let header: &ValidatorListHeaderV1 = bytemuck::from_bytes(header);

    if header.account_type != VALIDATOR_LIST_TYPE {
        return Err(ProgramError::InvalidAccountData);
    }

    let len = usize::try_from(u32::from_le_bytes(header.len)).map_err(|_| ProgramError::InvalidAccountData)?;
    let used = len
        .checked_mul(core::mem::size_of::<ValidatorStakeInfoV1>())
        .and_then(|bytes| entries.get(..bytes))
        .ok_or(ProgramError::InvalidAccountData)?;

    bytemuck::try_cast_slice(used).map_err(|_| ProgramError::InvalidAccountData)
}
