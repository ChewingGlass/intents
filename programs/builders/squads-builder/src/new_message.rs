//! The message that a proposal or an addition to a batch stores: one instruction, the
//! `registry.execute` of the nested call.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::{self, AccountData};
use intents_builder::Build;
use intents_engine::MessageInstruction;
use intents_message::MessageKey;
use intents_render::{sol, utc_time};
use intents_spec::builder::AccountMetaV1;
use intents_spec::invocation::nested_call::NestedCallView;
use intents_spec::{AccountRole, REGISTRY_PROGRAM};
use squads_builder_layout::{squads_message_with_tables, LookupTable, SquadsMessageError};

use crate::message::{active_table_addresses, AddressTable};
use crate::refusal::{Refusal, Stop};
use crate::squads::{SEED_EPHEMERAL_SIGNER, SEED_PREFIX, SQUADS};
use crate::vault_execute::{VaultExecute, NO_EXPIRY};

/// The stated inputs of the message. `vault` pays for the nested call. Squads derives the ephemeral
/// signers from `ephemeral_base`, which is the vault transaction or the batch.
pub struct NewMessage<'p> {
    pub vault: &'p Address,
    pub ephemeral_base: &'p Address,
    pub expires_at: Option<u64>,
    pub lookup_tables: &'p [[u8; 32]],
    pub rent_cap: Option<u64>,
    pub nested_call: &'p [u8],
    pub remaining: &'p [AccountView],
}

/// The message in Squads' compact form, and the number of ephemeral signers that sign it.
pub struct CompactMessage {
    pub bytes: Vec<u8>,
    pub ephemeral_signers: u8,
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

impl NewMessage<'_> {
    /// Outputs the bounds of the stored `execute`, and returns the message that holds it.
    pub fn build(&self, build: &mut Build<'_>) -> core::result::Result<CompactMessage, Stop> {
        let vault = intents_spec::Address(self.vault.to_bytes());
        let call = StoredInstruction::parse(self.nested_call).ok_or(Refusal::OtherExecute)?;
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
        let bytes = self.message(build, call, &signers)?;
        build.output_bytes(bounds_text(&execute).as_bytes())?;

        Ok(CompactMessage { bytes, ephemeral_signers })
    }

    /// The nested call, when it has the payer, the expiry and the rent cap of the inputs.
    fn stored_execute<'d>(
        &self,
        call: &StoredInstruction<'d>,
        vault: &intents_spec::Address,
    ) -> core::result::Result<VaultExecute<'d>, Refusal> {
        let addresses = call.accounts.iter().map(|key| key.address);

        VaultExecute::new(call.data, addresses, vault)
            .filter(|execute| execute.expires_at() == self.expires_at.unwrap_or(NO_EXPIRY))
            .filter(|execute| execute.rent_cap() == self.rent_cap.unwrap_or_default())
            .ok_or(Refusal::OtherExecute)
    }

    /// Squads signs for an ephemeral signer by seeds while it executes the transaction. So the new
    /// accounts must be the first ephemeral signers, in any order.
    fn check_ephemeral(
        &self,
        build: &mut Build<'_>,
        count: u8,
        new_accounts: &[intents_spec::Address],
    ) -> core::result::Result<(), Stop> {
        for index in 0..count {
            let seeds: [&[u8]; 4] = [SEED_PREFIX, self.ephemeral_base.as_ref(), SEED_EPHEMERAL_SIGNER, &[index]];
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
        self.lookup_tables.iter().map(|table| Address::new_from_array(*table)).collect()
    }

    /// Each lookup table's account, which an earlier round passed.
    fn table_accounts(&self) -> core::result::Result<Vec<AccountData<'_, AddressTable>>, Refusal> {
        let view = |address: &Address| self.remaining.iter().find(|view| view.address() == address);

        self.table_addresses()
            .iter()
            .map(|address| view(address).and_then(account::data::<AddressTable>).ok_or(Refusal::BadTable))
            .collect()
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
