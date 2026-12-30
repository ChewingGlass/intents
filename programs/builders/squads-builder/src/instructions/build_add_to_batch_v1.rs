//! An addition of the intent that the signer states to a draft batch. The transaction stores one
//! instruction, the `registry.execute` of the nested call.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::programs::System;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};

use crate::batch::Batch;
use crate::new_message::{ChecksOutputs, CompactMessage, NewMessage, Storing};
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{
    settings, Multisig, Proposal, DRAFT, INITIATE, SEED_PREFIX, SEED_PROPOSAL, SEED_TRANSACTION, SQUADS,
};

/// `vault` pays for the stated intent. The lookup tables, and then the batch's transactions when the
/// intent makes new accounts, come in `MoreAccounts` rounds.
#[derive(Accounts)]
#[instruction(_transaction_index: u64)]
pub struct BuildAddToBatchV1 {
    pub multisig: Loaded<Multisig>,
    pub member: AddressOnly,
    #[account(
        seeds = [SEED_PREFIX, multisig.address().as_ref(), SEED_TRANSACTION, &_transaction_index.to_le_bytes()],
        bump,
        seeds::program = SQUADS,
    )]
    pub batch: Loaded<Batch<'static>>,
    #[account(
        seeds = [
            SEED_PREFIX,
            multisig.address().as_ref(),
            SEED_TRANSACTION,
            &_transaction_index.to_le_bytes(),
            SEED_PROPOSAL,
        ],
        bump,
        seeds::program = SQUADS,
    )]
    pub proposal: Loaded<Proposal<'static>>,
    pub transaction: AddressOnly,
    pub vault: AddressOnly,
    pub system_program: Program<System>,
    /// The result account, which `execute` passes writable. `finish` then writes the addition there.
    pub result: AddressOnly,
}

/// The arguments of `BuildProposeV1Args`, and `transaction_number`, the place of the new transaction
/// in the batch. The first is 1.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildAddToBatchV1Args<'a> {
    pub transaction_index: u64,
    pub transaction_number: u32,
    pub expires_at: Option<u64>,
    pub lookup_tables: Option<Vec<[u8; 32]>>,
    pub rent_cap: Option<u64>,
    pub nested_call: &'a [u8],
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildAddToBatchV1>, args: BuildAddToBatchV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let addition = Addition { accounts: &ctx.accounts, args: &args };

    finish(addition.build(&mut build), build)
}

/// The next transaction of a draft batch, by the member that created the batch.
struct Addition<'p> {
    accounts: &'p BuildAddToBatchV1,
    args: &'p BuildAddToBatchV1Args<'p>,
}

impl Addition<'_> {
    fn build(&self, build: &mut Build<'_>) -> core::result::Result<(), Stop> {
        let accounts = self.accounts;
        let batch = accounts.batch.data()?;
        let batch = Batch::read(&batch)?;
        self.check_open(&batch)?;

        if batch.next_to_add()? != self.args.transaction_number {
            return Err(Refusal::NotNextNumber.into());
        }

        if batch.vault()?.0 != accounts.vault.address().to_bytes() {
            return Err(Refusal::NotTheVault.into());
        }

        let message = NewMessage {
            vault: accounts.vault.address(),
            ephemeral_base: accounts.batch.address(),
            expires_at: self.args.expires_at,
            lookup_tables: self.args.lookup_tables.as_deref().unwrap_or_default(),
            rent_cap: self.args.rent_cap,
            nested_call: self.args.nested_call,
            storing: Storing::BatchAddTransaction,
        };
        let message = message.build(build)?;

        if message.ephemeral_signers > 0 {
            check_first_new_accounts(build, &batch)?;
        }

        let checks = self.emit(build, message)?;

        Ok(build.outputs(&ChecksOutputs { checks: &checks })?)
    }

    /// The batch and its proposal have the stated index, the proposal is a draft, and the member can
    /// add to it.
    fn check_open(&self, batch: &Batch<'_>) -> core::result::Result<(), Stop> {
        let accounts = self.accounts;
        let member = accounts.member.address();
        let multisig = accounts.multisig.data()?;
        let proposal = accounts.proposal.data()?;
        let proposal = Proposal::read(&proposal)?;

        if settings(&multisig)?.permissions_of(member.as_array()) & INITIATE == 0 {
            return Err(Refusal::NotAnInitiator.into());
        }

        if batch.creator != member.as_array() {
            return Err(Refusal::NotTheCreator.into());
        }

        match proposal.status {
            DRAFT => Ok(()),
            _ => Err(Refusal::NotADraft.into()),
        }
    }

    /// Returns the checks of the message.
    fn emit(&self, build: &mut Build<'_>, message: CompactMessage) -> core::result::Result<String, Stop> {
        let accounts = self.accounts;
        let metas = [
            Meta::readonly(accounts.multisig.address()),
            Meta::readonly(accounts.proposal.address()),
            Meta::writable(accounts.batch.address()),
            Meta::writable(accounts.transaction.address()),
            Meta::signer(accounts.member.address()),
            Meta::rent_payer(),
            Meta::readonly(&SYSTEM),
        ];

        build.instruction_with_data(&SQUADS, &metas, message.storing_data)?;

        Ok(message.checks)
    }
}

/// Squads derives the ephemeral signers of every transaction from the batch, so two transactions that
/// make new accounts would make the same ones.
fn check_first_new_accounts(build: &mut Build<'_>, batch: &Batch<'_>) -> core::result::Result<(), Stop> {
    let makes_accounts = batch
        .transactions(build, 1..=batch.size)?
        .iter()
        .map(|transaction| Ok(!transaction.ephemeral_bumps()?.is_empty()))
        .collect::<core::result::Result<Vec<_>, Refusal>>()?;

    match makes_accounts.contains(&true) {
        true => Err(Refusal::SecondNewAccounts.into()),
        false => Ok(()),
    }
}
