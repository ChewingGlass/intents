//! A batch: one proposal over several stored messages, which Squads executes one at a time, in order.
//! Squads takes a new transaction only while the proposal is a draft, and a vote only once it is
//! active, so a batch that takes votes does not grow.

use alloc::vec::Vec;
use core::ops::RangeInclusive;

use intents_builder::account::{self, AccountData, ProgramAccount};
use intents_builder::Build;
use intents_spec::Address as SpecAddress;
use pinocchio::address::Address;

use crate::refusal::{Refusal, Stop};
use crate::squads::{vault_address, Reader, SEED_PREFIX, SEED_TRANSACTION, SQUADS};

const SEED_BATCH_TRANSACTION: &[u8] = b"batch_transaction";

/// A batch's multisig, its creator, its index, and the counts of its transactions.
pub struct Batch<'d> {
    pub multisig: &'d [u8; 32],
    pub creator: &'d [u8; 32],
    pub index: u64,
    pub vault_index: u8,
    vault_bump: u8,
    pub size: u32,
    executed: u32,
}

impl ProgramAccount for Batch<'_> {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &[0x9c, 0xc2, 0x46, 0x2c, 0x16, 0x58, 0x89, 0x2c];
}

impl<'d> Batch<'d> {
    pub fn read(data: &'d AccountData<'_, Batch<'_>>) -> Result<Self, Refusal> {
        let mut reader = Reader::fields(data);
        let multisig = reader.address()?;
        let creator = reader.address()?;
        let index = reader.u64()?;
        let [_, vault_index, vault_bump] = *reader.array()?;
        let size = reader.u32()?;
        let executed = reader.u32()?;

        Ok(Self { multisig, creator, index, vault_index, vault_bump, size, executed })
    }

    /// Refuses a batch of another multisig or index.
    pub fn require(&self, multisig: &Address, index: u64) -> Result<(), Refusal> {
        match self.multisig == multisig.as_array() && self.index == index {
            true => Ok(()),
            false => Err(Refusal::WrongTransaction),
        }
    }

    /// The vault that signs each transaction's instructions.
    pub fn vault(&self) -> Result<SpecAddress, Refusal> {
        vault_address(self.multisig, self.vault_index, self.vault_bump)
    }

    /// The number of the one transaction that Squads executes next.
    pub fn next_to_execute(&self) -> Option<u32> {
        self.executed.checked_add(1).filter(|number| *number <= self.size)
    }

    /// The number of the transaction that Squads adds next.
    pub fn next_to_add(&self) -> Result<u32, Refusal> {
        self.size.checked_add(1).ok_or(Refusal::BadAccount)
    }

    /// The transactions with `numbers`, which take a `MoreAccounts` round. A stored transaction does
    /// not name its batch, so only its address binds it to the batch and to its number.
    pub fn transactions<'a>(
        &self,
        build: &mut Build<'a>,
        numbers: RangeInclusive<u32>,
    ) -> Result<Vec<BatchTransaction<'a>>, Stop> {
        let index = self.index.to_le_bytes();
        let addresses = numbers
            .map(|number| {
                let number = number.to_le_bytes();
                let seeds: [&[u8]; 6] =
                    [SEED_PREFIX, self.multisig, SEED_TRANSACTION, &index, SEED_BATCH_TRANSACTION, &number];

                Ok(build.program_address(&seeds, &SQUADS)?)
            })
            .collect::<Result<Vec<_>, Stop>>()?;
        let views = build.require_accounts(&addresses)?;

        addresses
            .into_iter()
            .zip(views)
            .map(|(address, view)| {
                let data = account::data::<StoredBatchTransaction>(view).ok_or(Refusal::NotSquads)?;

                Ok(BatchTransaction { address, data })
            })
            .collect()
    }
}

/// The account of one transaction of a batch.
pub struct StoredBatchTransaction;

impl ProgramAccount for StoredBatchTransaction {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &[0xc4, 0x79, 0x2e, 0x24, 0x0c, 0x13, 0xfc, 0x07];
}

pub struct BatchTransaction<'a> {
    pub address: Address,
    data: AccountData<'a, StoredBatchTransaction>,
}

impl BatchTransaction<'_> {
    /// The bump and the ephemeral signers' bumps come before the message.
    pub fn message(&self) -> Result<&[u8], Refusal> {
        let mut reader = Reader::fields(&self.data);
        reader.byte()?;
        reader.list(1)?;

        Ok(reader.rest())
    }

    pub fn ephemeral_bumps(&self) -> Result<&[u8], Refusal> {
        let mut reader = Reader::fields(&self.data);
        reader.byte()?;

        reader.list(1)
    }
}
