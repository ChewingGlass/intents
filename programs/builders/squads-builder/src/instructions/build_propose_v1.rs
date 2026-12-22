//! A proposal of the intent that the signer states, at the multisig's next index. The transaction
//! stores one instruction, the `registry.execute` of the nested call.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::programs::System;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};

use crate::new_message::{CompactMessage, NewMessage};
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{Multisig, Settings, INITIATE, PROPOSAL_CREATE, SQUADS, VAULT_TRANSACTION_CREATE};

/// The accounts of a vote, the vault, which pays for the stated intent, then the System program and
/// the result account. The lookup tables come in a `MoreAccounts` round.
#[derive(Accounts)]
pub struct BuildProposeV1 {
    pub multisig: Loaded<Settings<'static>>,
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
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildProposeV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;
    let proposal = Proposed { accounts: &ctx.accounts, remaining, args: &args };

    finish(proposal.build(&mut build), build)
}

/// A proposal at the multisig's next index. The rent payer funds the transaction and the proposal.
struct Proposed<'p> {
    accounts: &'p BuildProposeV1,
    remaining: &'p [AccountView],
    args: &'p BuildProposeV1Args<'p>,
}

impl Proposed<'_> {
    fn build(&self, build: &mut Build<'_>) -> core::result::Result<(), Stop> {
        let accounts = self.accounts;
        let settings = accounts.multisig.data()?;
        let settings = Multisig::read(&settings, accounts.member.address())?;

        if settings.member_permissions & INITIATE == 0 {
            return Err(Refusal::NotAnInitiator.into());
        }

        if settings.transaction_index.checked_add(1) != Some(self.args.transaction_index) {
            return Err(Refusal::NotNextIndex.into());
        }

        let vault_seeds: [&[u8]; 4] = [b"multisig", accounts.multisig.address().as_ref(), b"vault", &[0]];
        let vault = build.program_address(&vault_seeds, &SQUADS)?;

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
            remaining: self.remaining,
        };
        let message = message.build(build)?;

        self.emit(build, &message)
    }

    /// Vault 0, with an ephemeral signer for each new account.
    fn emit(&self, build: &mut Build<'_>, message: &CompactMessage) -> core::result::Result<(), Stop> {
        let accounts = self.accounts;
        let message_len = u32::try_from(message.bytes.len()).map_err(|_| Refusal::TooLarge)?;
        let create_data = [
            &VAULT_TRANSACTION_CREATE[..],
            &[0, message.ephemeral_signers],
            &message_len.to_le_bytes(),
            &message.bytes,
            &[0],
        ]
        .concat();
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

        build.instruction(&SQUADS, &create, &create_data)?;
        Ok(build.instruction(&SQUADS, &proposal, &proposal_data)?)
    }
}
