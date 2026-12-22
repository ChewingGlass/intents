//! A proposal of the intent that the signer states, at the multisig's next index. The transaction
//! stores one instruction, the `registry.execute` of the nested call.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::programs::System;
use intents_builder::account::{self, AccountData, AddressOnly, Loaded};
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};
use intents_engine::MessageInstruction;
use intents_message::MessageKey;
use intents_render::{sol, utc_time};
use intents_spec::builder::AccountMetaV1;
use intents_spec::invocation::nested_call::NestedCallView;
use intents_spec::{AccountRole, REGISTRY_PROGRAM};
use squads_builder_layout::{squads_message_with_tables, LookupTable, SquadsMessageError};

use crate::message::{active_table_addresses, AddressTable};
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{
    Multisig, Settings, INITIATE, PROPOSAL_CREATE, SEED_EPHEMERAL_SIGNER, SEED_PREFIX, SQUADS, VAULT_TRANSACTION_CREATE,
};
use crate::vault_execute::{VaultExecute, NO_EXPIRY};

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

/// The nested call as the one instruction of the stored message.
struct StoredInstruction<'a> {
    accounts: Vec<MessageKey>,
    data: &'a [u8],
}

impl<'a> StoredInstruction<'a> {
    fn parse(nested_call: &'a [u8]) -> Option<Self> {
        let call = NestedCallView::parse(nested_call).ok()?;
        let key = |meta: &AccountMetaV1| Some(MessageKey { address: meta.address, role: meta.role().ok()? });

        Some(Self { accounts: call.accounts.iter().map(key).collect::<Option<_>>()?, data: call.data })
    }
}

impl MessageInstruction for StoredInstruction<'_> {
    fn program(&self) -> intents_spec::Address {
        REGISTRY_PROGRAM
    }

    fn account_count(&self) -> usize {
        self.accounts.len()
    }

    fn account(&self, index: usize) -> Option<(intents_spec::Address, AccountRole)> {
        self.accounts.get(index).map(|key| (key.address, key.role))
    }

    fn data(&self) -> &[u8] {
        self.data
    }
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

        let vault = intents_spec::Address(vault.to_bytes());
        let call = StoredInstruction::parse(self.args.nested_call).ok_or(Refusal::OtherExecute)?;
        let execute = self.stored_execute(&call, &vault)?;
        execute.check_unexpired()?;

        let new_accounts: Vec<intents_spec::Address> = call
            .accounts
            .iter()
            .filter(|key| key.role.signer() && key.address != vault)
            .map(|key| key.address)
            .collect();
        let ephemeral_signers = u8::try_from(new_accounts.len()).map_err(|_| Refusal::TooLarge)?;
        self.check_ephemeral(build, ephemeral_signers, &new_accounts)?;

        let signers = [&[vault], new_accounts.as_slice()].concat();
        let message = self.message(build, call, &signers)?;
        build.output_bytes(bounds_text(&execute).as_bytes())?;

        self.emit(build, &message, ephemeral_signers)
    }

    /// The nested call, when it has the payer, the expiry and the rent cap of the inputs.
    fn stored_execute<'d>(
        &self,
        call: &StoredInstruction<'d>,
        vault: &intents_spec::Address,
    ) -> core::result::Result<VaultExecute<'d>, Refusal> {
        let addresses = call.accounts.iter().map(|key| key.address);

        VaultExecute::new(call.data, addresses, vault)
            .filter(|execute| execute.expires_at() == self.args.expires_at.unwrap_or(NO_EXPIRY))
            .filter(|execute| execute.rent_cap() == self.args.rent_cap.unwrap_or_default())
            .ok_or(Refusal::OtherExecute)
    }

    /// Squads signs for an ephemeral signer by seeds while it executes the transaction. So the new
    /// accounts must be the transaction's first ephemeral signers, in any order.
    fn check_ephemeral(
        &self,
        build: &mut Build<'_>,
        count: u8,
        new_accounts: &[intents_spec::Address],
    ) -> core::result::Result<(), Stop> {
        let transaction = self.accounts.transaction.address();

        for index in 0..count {
            let seeds: [&[u8]; 4] = [SEED_PREFIX, transaction.as_ref(), SEED_EPHEMERAL_SIGNER, &[index]];
            let signer = build.program_address(&seeds, &SQUADS)?.to_bytes();

            if !new_accounts.iter().any(|new_account| new_account.0 == signer) {
                return Err(Refusal::NotEphemeralSigner.into());
            }
        }

        Ok(())
    }

    /// The compact message of the one instruction.
    fn message(
        &self,
        build: &mut Build<'_>,
        instruction: StoredInstruction<'_>,
        signers: &[intents_spec::Address],
    ) -> core::result::Result<Vec<u8>, Stop> {
        build.require_accounts(&self.table_addresses())?;

        let accounts = self.table_accounts()?;
        let tables = self
            .table_addresses()
            .iter()
            .zip(&accounts)
            .map(|(table, data)| {
                let address = intents_spec::Address(table.to_bytes());

                Ok(LookupTable { address, addresses: active_table_addresses(data)? })
            })
            .collect::<core::result::Result<Vec<_>, Refusal>>()?;

        match squads_message_with_tables(&[instruction], signers, &tables) {
            Ok(message) => Ok(message.bytes),
            Err(SquadsMessageError::NotMultisigSigner) => Err(Refusal::NotVaultSigner.into()),
            Err(SquadsMessageError::UnusedTable) => Err(Refusal::UnusedTable.into()),
            Err(
                SquadsMessageError::TooManyAccounts
                | SquadsMessageError::TooManyInstructions
                | SquadsMessageError::DataTooLong,
            ) => Err(Refusal::TooLarge.into()),
        }
    }

    fn table_addresses(&self) -> Vec<Address> {
        let tables = self.args.lookup_tables.as_deref().unwrap_or_default();

        tables.iter().map(|table| Address::new_from_array(*table)).collect()
    }

    /// Each lookup table's account, which an earlier round passed.
    fn table_accounts(&self) -> core::result::Result<Vec<AccountData<'_, AddressTable>>, Refusal> {
        let view = |address: &Address| self.remaining.iter().find(|view| view.address() == address);

        self.table_addresses()
            .iter()
            .map(|address| view(address).and_then(account::data::<AddressTable>).ok_or(Refusal::BadTable))
            .collect()
    }

    /// Vault 0, with an ephemeral signer for each new account.
    fn emit(&self, build: &mut Build<'_>, message: &[u8], ephemeral_signers: u8) -> core::result::Result<(), Stop> {
        let accounts = self.accounts;
        let message_len = u32::try_from(message.len()).map_err(|_| Refusal::TooLarge)?;
        let create_data =
            [&VAULT_TRANSACTION_CREATE[..], &[0, ephemeral_signers], &message_len.to_le_bytes(), message, &[0]]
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

/// The bounds of the stored `execute`, each after a comma. The rent cap shows only when the vault may
/// spend some.
fn bounds_text(execute: &VaultExecute<'_>) -> String {
    let rent = match execute.rent_cap() {
        0 => String::new(),
        rent_cap => alloc::format!(", the vault loses at most {} SOL more than each intent states", sol(rent_cap)),
    };
    let expiry = match execute.expires_at() {
        NO_EXPIRY => String::new(),
        expires_at => alloc::format!(", refused after {}", utc_time(expires_at)),
    };

    alloc::format!("{rent}{expiry}")
}
