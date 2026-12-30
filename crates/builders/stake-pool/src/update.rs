//! The instructions of the update, packed into transactions of at most 64 accounts. The account
//! limit holds a transaction to 25 validators, about 480,000 compute units.

use intents_planner::{AccountMeta, Budget, Instruction, Transaction, CLOCK_SYSVAR};
use intents_spec::{AccountRole, Address};

use crate::layout::{validator_entries, StakePoolHeadV1, ValidatorStakeInfoV1};
use crate::{PoolError, SPL_STAKE_POOL};

const UPDATE_VALIDATOR_LIST_BALANCE: u8 = 6;
const UPDATE_STAKE_POOL_BALANCE: u8 = 7;
const CLEANUP_REMOVED_VALIDATOR_ENTRIES: u8 = 8;
const NO_MERGE_FALSE: u8 = 0;
/// Upstream's clients update 5 validators in each instruction.
const VALIDATORS_PER_UPDATE: usize = 5;

const STAKE_PROGRAM: Address =
    Address(solana_address::Address::from_str_const("Stake11111111111111111111111111111111111111").to_bytes());
const STAKE_HISTORY: Address =
    Address(solana_address::Address::from_str_const("SysvarStakeHistory1111111111111111111111111").to_bytes());

/// A stake pool and its validator list, as the chain holds them.
pub struct PoolAccounts<'a> {
    pub address: Address,
    pub pool: &'a [u8],
    pub validator_list: &'a [u8],
}

/// Whether the pool's update has not run in `epoch`.
pub fn update_due(pool: &[u8], epoch: u64) -> Result<bool, PoolError> {
    Ok(StakePoolHeadV1::read(pool)?.last_update_epoch() < epoch)
}

pub fn validator_list_address(pool: &[u8]) -> Result<Address, PoolError> {
    Ok(StakePoolHeadV1::read(pool)?.validator_list())
}

/// The update of the pool in transactions that `fee_payer` alone signs, in the order that they
/// must land. The last one holds `UpdateStakePoolBalance`, which needs every validator updated.
/// The stake pool program skips a validator that an earlier update of the epoch covered, so a
/// transaction lands after another party ran the update.
pub fn epoch_update(accounts: &PoolAccounts<'_>, fee_payer: Address) -> Result<Vec<Transaction>, PoolError> {
    let head = StakePoolHeadV1::read(accounts.pool)?;
    let pool = PoolUpdate::new(accounts.address, head)?;
    let entries = validator_entries(accounts.validator_list)?;
    let stake_accounts = entries.iter().map(|entry| pool.stake_accounts(entry)).collect::<Result<Vec<_>, _>>()?;

    let starts = (0u32..).step_by(VALIDATORS_PER_UPDATE);
    let list_updates = stake_accounts
        .chunks(VALIDATORS_PER_UPDATE)
        .zip(starts)
        .map(|(chunk, start)| pool.list_update(chunk.iter().flatten(), start));
    let instructions = list_updates.chain([pool.balance_update(), pool.cleanup()]);

    Ok(packed(fee_payer, instructions))
}

/// Each instruction in the last transaction while that transaction fits a v1 message, and in a new
/// one after.
fn packed(fee_payer: Address, instructions: impl Iterator<Item = Instruction>) -> Vec<Transaction> {
    let empty = Transaction { fee_payer, instructions: Vec::new(), budget: Budget::MAXIMUM, priority_fee_lamports: 0 };
    let mut transactions: Vec<Transaction> = Vec::new();

    for instruction in instructions {
        let fits_last = transactions.last().is_some_and(|last| {
            let mut grown = last.clone();
            grown.instructions.push(instruction.clone());

            grown.check_fit().is_ok()
        });

        match (fits_last, transactions.last_mut()) {
            (true, Some(last)) => last.instructions.push(instruction),
            (false, _) | (true, None) => {
                transactions.push(Transaction { instructions: vec![instruction], ..empty.clone() })
            }
        }
    }

    transactions
}

struct PoolUpdate<'h> {
    address: Address,
    head: &'h StakePoolHeadV1,
    withdraw_authority: Address,
}

impl<'h> PoolUpdate<'h> {
    fn new(address: Address, head: &'h StakePoolHeadV1) -> Result<Self, PoolError> {
        let withdraw_authority = stake_pool_address(&[&address.0, b"withdraw"])?;

        Ok(Self { address, head, withdraw_authority })
    }

    /// The validator stake account and the transient stake account of `entry`. The stake pool
    /// program checks each address.
    fn stake_accounts(&self, entry: &ValidatorStakeInfoV1) -> Result<[Address; 2], PoolError> {
        let vote = entry.vote_account_address.as_slice();
        let pool = self.address.0.as_slice();
        let validator = match entry.validator_seed() {
            Some(seed) => stake_pool_address(&[vote, pool, seed])?,
            None => stake_pool_address(&[vote, pool])?,
        };
        let transient = stake_pool_address(&[b"transient", vote, pool, &entry.transient_seed_suffix])?;

        Ok([validator, transient])
    }

    fn list_update<'a>(&self, stake_accounts: impl Iterator<Item = &'a Address>, start: u32) -> Instruction {
        let fixed = [
            readonly(self.address),
            readonly(self.withdraw_authority),
            writable(self.head.validator_list()),
            writable(self.head.reserve()),
            readonly(CLOCK_SYSVAR),
            readonly(STAKE_HISTORY),
            readonly(STAKE_PROGRAM),
        ];
        let accounts = fixed.into_iter().chain(stake_accounts.copied().map(writable)).collect();
        let data = [&[UPDATE_VALIDATOR_LIST_BALANCE][..], &start.to_le_bytes(), &[NO_MERGE_FALSE]].concat();

        Instruction { program: SPL_STAKE_POOL, accounts, data }
    }

    fn balance_update(&self) -> Instruction {
        let accounts = vec![
            writable(self.address),
            readonly(self.withdraw_authority),
            writable(self.head.validator_list()),
            readonly(self.head.reserve()),
            writable(self.head.manager_fee_account()),
            writable(self.head.pool_mint()),
            readonly(self.head.token_program()),
        ];

        Instruction { program: SPL_STAKE_POOL, accounts, data: vec![UPDATE_STAKE_POOL_BALANCE] }
    }

    fn cleanup(&self) -> Instruction {
        let accounts = vec![readonly(self.address), writable(self.head.validator_list())];

        Instruction { program: SPL_STAKE_POOL, accounts, data: vec![CLEANUP_REMOVED_VALIDATOR_ENTRIES] }
    }
}

fn stake_pool_address(seeds: &[&[u8]]) -> Result<Address, PoolError> {
    intents_engine::find_program_address(seeds, &SPL_STAKE_POOL).ok_or(PoolError::NoStakeAddress)
}

fn readonly(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Readonly }
}

fn writable(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Writable }
}
