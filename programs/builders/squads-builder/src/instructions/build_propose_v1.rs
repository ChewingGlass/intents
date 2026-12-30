//! A proposal of the intent that the signer states, at the multisig's next index. The transaction
//! stores one instruction, the `registry.execute` of the nested call.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::programs::System;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};

use crate::new_message::{ChecksOutputs, CompactMessage, NewMessage, Storing};
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{first_vault, settings, Multisig, INITIATE, PROPOSAL_CREATE, SQUADS};

/// The accounts of a vote, the vault, which pays for the stated intent, then the System program and
/// the result account. The lookup tables come in a `MoreAccounts` round.
#[derive(Accounts)]
pub struct BuildProposeV1 {
    pub multisig: Loaded<Multisig>,
    pub member: AddressOnly,
    pub transaction: AddressOnly,
    pub proposal: AddressOnly,
    pub vault: AddressOnly,
    pub system_program: Program<System>,
    /// The result account, which `execute` passes writable. `finish` then writes the proposal there.
    pub result: AddressOnly,
}

/// `expires_at` is the Unix time after which the stored `execute` does not run. The stored message
/// loads keys from `lookup_tables`. `rent_cap` is the most that the vault spends on new accounts,
/// zero when it is absent. `nested_call` is the `execute` to store. The registry checks that it runs
/// the stated intent.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildProposeV1Args<'a> {
    pub transaction_index: u64,
    pub expires_at: Option<u64>,
    pub lookup_tables: Option<Vec<[u8; 32]>>,
    pub rent_cap: Option<u64>,
    pub nested_call: &'a [u8],
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildProposeV1>, args: BuildProposeV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let proposal = Proposed { accounts: &ctx.accounts, args: &args };

    finish(proposal.build(&mut build), build)
}

/// A proposal at the multisig's next index. The rent payer funds the transaction and the proposal.
struct Proposed<'p> {
    accounts: &'p BuildProposeV1,
    args: &'p BuildProposeV1Args<'p>,
}

impl Proposed<'_> {
    fn build(&self, build: &mut Build<'_>) -> core::result::Result<(), Stop> {
        let accounts = self.accounts;
        let multisig = accounts.multisig.data()?;
        let settings = settings(&multisig)?;

        if settings.permissions_of(accounts.member.address().as_array()) & INITIATE == 0 {
            return Err(Refusal::NotAnInitiator.into());
        }

        if settings.transaction_index.checked_add(1) != Some(self.args.transaction_index) {
            return Err(Refusal::NotNextIndex.into());
        }

        let vault = first_vault(build, accounts.multisig.address())?;

        if vault != *accounts.vault.address() {
            return Err(Refusal::NotTheVault.into());
        }

        let message = NewMessage {
            vault: accounts.vault.address(),
            ephemeral_base: accounts.transaction.address(),
            expires_at: self.args.expires_at,
            lookup_tables: self.args.lookup_tables.as_deref().unwrap_or_default(),
            rent_cap: self.args.rent_cap,
            nested_call: self.args.nested_call,
            storing: Storing::VaultTransactionCreate,
        };
        let message = message.build(build)?;
        let checks = self.emit(build, message)?;

        Ok(build.outputs(&ChecksOutputs { checks: &checks })?)
    }

    /// Vault 0, with an ephemeral signer for each new account. Returns the checks of the message.
    fn emit(&self, build: &mut Build<'_>, message: CompactMessage) -> core::result::Result<String, Stop> {
        let accounts = self.accounts;
        let proposal_data = [&PROPOSAL_CREATE[..], &self.args.transaction_index.to_le_bytes(), &[0]].concat();
        let rent_payer = Meta::rent_payer();
        let create = [
            Meta::writable(accounts.multisig.address()),
            Meta::writable(accounts.transaction.address()),
            Meta::signer(accounts.member.address()),
            rent_payer,
            Meta::readonly(&SYSTEM),
        ];
        let proposal = [
            Meta::readonly(accounts.multisig.address()),
            Meta::writable(accounts.proposal.address()),
            Meta::signer(accounts.member.address()),
            rent_payer,
            Meta::readonly(&SYSTEM),
        ];

        build.instruction_with_data(&SQUADS, &create, message.storing_data)?;
        build.instruction(&SQUADS, &proposal, &proposal_data)?;

        Ok(message.checks)
    }
}
