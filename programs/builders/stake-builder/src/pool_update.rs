//! A stake pool's epoch update, which anyone can run and which moves no funds of its runner:
//! `UpdateValidatorListBalance` over the validator list in parts of 5, then `UpdateStakePoolBalance`
//! and `CleanupRemovedValidatorEntries`, as upstream's clients order them. The update writes only the
//! pool's accounts: the pool, its validator list, its reserve, its validator and transient stake
//! accounts, its manager fee account and its mint.

use alloc::vec::Vec;
use core::ops::Range;

use intents_builder::programs::CLOCK_SYSVAR;
use intents_builder::{Build, Meta};
use pinocchio::address::Address;
use pinocchio::error::ProgramError;

use crate::refusal::Stop;
use crate::stake_pool::{StakePoolHeadV1, ValidatorStakeInfoV1};
use crate::{SPL_STAKE_POOL, STAKE_HISTORY, STAKE_PROGRAM};

const UPDATE_VALIDATOR_LIST_BALANCE: u8 = 6;
const UPDATE_STAKE_POOL_BALANCE: u8 = 7;
const CLEANUP_REMOVED_VALIDATOR_ENTRIES: u8 = 8;
const NO_MERGE_FALSE: u8 = 0;
/// The program's own client updates 5 validators in each instruction.
const VALIDATORS_PER_INSTRUCTION: usize = 5;

/// The most validators that one text updates, with the pool's balance. Each validator adds its two
/// stake accounts, and a Vector text of 16 then names 60 of the 64 accounts of a v1 transaction
/// (`registry` test `vector::stale_pool`). The rest leaves room for the guard counter that a text
/// can register before it.
pub const VALIDATORS_PER_TEXT: usize = 16;

/// The update that a pool needs in this epoch. The validators that the epoch has not updated start at
/// `first_due`, because each part of the update starts at the first of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DueUpdate {
    first_due: usize,
    validators: usize,
}

impl DueUpdate {
    /// `None` when the pool's update ran in `epoch`.
    pub(crate) fn of(head: &StakePoolHeadV1, entries: &[ValidatorStakeInfoV1], epoch: u64) -> Option<Self> {
        if head.last_update_epoch() >= epoch {
            return None;
        }

        let first_due = entries.iter().position(|entry| entry.last_update_epoch() < epoch).unwrap_or(entries.len());

        Some(Self { first_due, validators: entries.len() })
    }

    /// The texts that the update takes, each of at most [`VALIDATORS_PER_TEXT`] validators. The last
    /// one updates the balance, so a pool whose validators are all updated takes one.
    pub(crate) fn texts(&self) -> usize {
        self.validators.saturating_sub(self.first_due).div_ceil(VALIDATORS_PER_TEXT).max(1)
    }

    /// The validators of the next text, from `first_due`.
    pub(crate) fn next_text(&self, first_due: usize) -> Range<usize> {
        let start = first_due.min(self.validators);

        start..start.saturating_add(VALIDATORS_PER_TEXT).min(self.validators)
    }

    pub(crate) fn first_due(&self) -> usize {
        self.first_due
    }

    /// Whether a text that ends at `end` updates the last validator, and so the balance too.
    pub(crate) fn ends_at(&self, end: usize) -> bool {
        end == self.validators
    }
}

/// A pool, with the address of its withdraw authority, which every update instruction names.
pub(crate) struct StakePool<'a> {
    pub(crate) address: &'a Address,
    pub(crate) head: &'a StakePoolHeadV1,
    pub(crate) withdraw_authority: Address,
}

impl<'a> StakePool<'a> {
    pub(crate) fn new(
        build: &Build<'_>,
        address: &'a Address,
        head: &'a StakePoolHeadV1,
    ) -> Result<Self, ProgramError> {
        let withdraw_authority = build.program_address(&[address.as_ref(), b"withdraw"], &SPL_STAKE_POOL)?;

        Ok(Self { address, head, withdraw_authority })
    }

    /// `UpdateValidatorListBalance` for the validators of `range`, which index `entries`.
    pub(crate) fn update_validators(
        &self,
        build: &mut Build<'_>,
        entries: &[ValidatorStakeInfoV1],
        range: Range<usize>,
    ) -> Result<(), Stop> {
        let list = self.head.validator_list();
        let chosen = entries.get(range.clone()).ok_or(ProgramError::InvalidArgument)?;
        let stake_accounts = chosen.iter().map(|entry| self.stake_accounts(entry)).collect::<Result<Vec<_>, _>>()?;
        let starts = range.step_by(VALIDATORS_PER_INSTRUCTION);

        for (chunk, start) in stake_accounts.chunks(VALIDATORS_PER_INSTRUCTION).zip(starts) {
            let fixed = [
                Meta::readonly(self.address),
                Meta::readonly(&self.withdraw_authority),
                Meta::writable(&list),
                Meta::writable(&self.head.reserve()),
                Meta::readonly(&CLOCK_SYSVAR),
                Meta::readonly(&STAKE_HISTORY),
                Meta::readonly(&STAKE_PROGRAM),
            ];
            let metas: Vec<Meta> = fixed.into_iter().chain(chunk.iter().flatten().map(Meta::writable)).collect();
            let start = u32::try_from(start).map_err(|_| ProgramError::InvalidArgument)?;
            let data = [&[UPDATE_VALIDATOR_LIST_BALANCE][..], &start.to_le_bytes(), &[NO_MERGE_FALSE]].concat();

            build.instruction(&SPL_STAKE_POOL, &metas, &data)?;
        }

        Ok(())
    }

    /// `UpdateStakePoolBalance` and `CleanupRemovedValidatorEntries`, which need every validator
    /// updated in this epoch.
    pub(crate) fn update_balance(&self, build: &mut Build<'_>) -> Result<(), Stop> {
        let list = self.head.validator_list();
        let balance = [
            Meta::writable(self.address),
            Meta::readonly(&self.withdraw_authority),
            Meta::writable(&list),
            Meta::readonly(&self.head.reserve()),
            Meta::writable(&self.head.manager_fee_account()),
            Meta::writable(&self.head.pool_mint()),
            Meta::readonly(&self.head.token_program()),
        ];
        let cleanup = [Meta::readonly(self.address), Meta::writable(&list)];

        build.instruction(&SPL_STAKE_POOL, &balance, &[UPDATE_STAKE_POOL_BALANCE])?;
        build.instruction(&SPL_STAKE_POOL, &cleanup, &[CLEANUP_REMOVED_VALIDATOR_ENTRIES])?;

        Ok(())
    }

    /// The validator stake account and the transient stake account of `entry`. The stake pool
    /// program checks each address.
    fn stake_accounts(&self, entry: &ValidatorStakeInfoV1) -> Result<[Address; 2], ProgramError> {
        let vote = entry.vote_account_address.as_slice();
        let pool = self.address.as_ref();
        let validator = match entry.validator_seed() {
            Some(seed) => find_stake_pool_address(&[vote, pool, seed])?,
            None => find_stake_pool_address(&[vote, pool])?,
        };
        let transient_seeds = [b"transient".as_slice(), vote, pool, &entry.transient_seed_suffix];

        Ok([validator, find_stake_pool_address(&transient_seeds)?])
    }
}

fn find_stake_pool_address(seeds: &[&[u8]]) -> Result<Address, ProgramError> {
    Address::try_find_program_address(seeds, &SPL_STAKE_POOL)
        .map(|(address, _)| address)
        .ok_or(ProgramError::InvalidSeeds)
}
