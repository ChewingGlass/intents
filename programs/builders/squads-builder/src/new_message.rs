//! The message that a proposal or an addition to a batch stores: one instruction, the
//! `registry.execute` of the nested call.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account;
use intents_builder::address::to_spec;
use intents_builder::outputs;
use intents_builder::Build;
use intents_engine::MessageInstruction;
use intents_message::MessageKey;
use intents_render::{sol, utc_time};
use intents_spec::builder::AccountMetaV1;
use intents_spec::invocation::nested_call::NestedCallView;
use intents_spec::{AccountRole, REGISTRY_PROGRAM};
use squads_builder_layout::{compile_squads_message, CompiledMessage, LookupTable, SquadsMessageError};

use crate::message::{active_table_addresses, AddressTable};
use crate::refusal::{Refusal, Stop};
use crate::squads::{BATCH_ADD_TRANSACTION, SEED_EPHEMERAL_SIGNER, SEED_PREFIX, SQUADS, VAULT_TRANSACTION_CREATE};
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
    pub storing: Storing,
}

/// The Squads instruction that stores the message.
#[derive(Clone, Copy)]
pub enum Storing {
    /// Vault 0, no memo.
    VaultTransactionCreate,
    BatchAddTransaction,
}

/// The data of the instruction that stores the message in Squads' compact form, and the bounds of
/// the stored `execute` in words.
pub struct CompactMessage {
    pub storing_data: Vec<u8>,
    pub ephemeral_signers: u8,
    pub checks: String,
}

outputs! {
    /// The outputs of `multisig.propose` and `multisig.addToBatch`.
    pub struct ChecksOutputs<'a> {
        pub checks: &'a str,
    }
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
    /// The message that holds the stored `execute`.
    pub fn build(&self, build: &mut Build<'_>) -> core::result::Result<CompactMessage, Stop> {
        let vault = to_spec(self.vault);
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
        let storing_data = self.storing_data(build, call, &signers, ephemeral_signers)?;

        Ok(CompactMessage { storing_data, ephemeral_signers, checks: bounds_text(&execute) })
    }

    /// The nested call, when it has the payer, the expiry and the rent cap of the inputs.
    fn stored_execute<'d>(
        &self,
        call: &StoredInstruction<'d>,
        vault: &intents_spec::Address,
    ) -> core::result::Result<VaultExecute<'d>, Refusal> {
        VaultExecute::new(call.data, |position| call.accounts.get(position).map(|key| key.address), vault)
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

    /// The data of the storing instruction, with the compact message of the one instruction
    /// compiled into it.
    fn storing_data(
        &self,
        build: &mut Build<'_>,
        instruction: StoredInstruction<'_>,
        signers: &[intents_spec::Address],
        ephemeral_signers: u8,
    ) -> core::result::Result<Vec<u8>, Stop> {
        let addresses: Vec<Address> = self.lookup_tables.iter().map(|table| Address::new_from_array(*table)).collect();
        let accounts = build
            .require_accounts(&addresses)?
            .iter()
            .map(|account| account::data::<AddressTable>(account).ok_or(Refusal::BadTable))
            .collect::<core::result::Result<Vec<_>, _>>()?;
        let tables = self
            .lookup_tables
            .iter()
            .zip(&accounts)
            .map(|(table, data)| {
                Ok(LookupTable { address: intents_spec::Address(*table), addresses: active_table_addresses(data)? })
            })
            .collect::<core::result::Result<Vec<_>, Refusal>>()?;

        let instructions = [instruction];
        let message = compile_squads_message(&instructions, signers, &tables).map_err(refusal)?;

        Ok(self.storing.data(ephemeral_signers, &message)?)
    }
}

impl Storing {
    fn data(
        self,
        ephemeral_signers: u8,
        message: &CompiledMessage<'_, StoredInstruction<'_>>,
    ) -> core::result::Result<Vec<u8>, Refusal> {
        let message_len = u32::try_from(message.byte_len()).map_err(|_| Refusal::TooLarge)?.to_le_bytes();
        let (head, tail): ([&[u8]; 3], &[u8]) = match self {
            Self::VaultTransactionCreate => ([&VAULT_TRANSACTION_CREATE, &[0, ephemeral_signers], &message_len], &[0]),
            Self::BatchAddTransaction => ([&BATCH_ADD_TRANSACTION, &[ephemeral_signers], &message_len], &[]),
        };
        let head_len = head.iter().map(|part| part.len()).fold(0, usize::saturating_add);
        let mut data = Vec::with_capacity(head_len.saturating_add(message.byte_len()).saturating_add(tail.len()));

        head.iter().for_each(|part| data.extend_from_slice(part));
        message.write(&mut data).map_err(refusal)?;
        data.extend_from_slice(tail);

        Ok(data)
    }
}

fn refusal(error: SquadsMessageError) -> Refusal {
    match error {
        SquadsMessageError::NotMultisigSigner => Refusal::NotVaultSigner,
        SquadsMessageError::UnusedTable => Refusal::UnusedTable,
        SquadsMessageError::TooManyAccounts
        | SquadsMessageError::TooManyInstructions
        | SquadsMessageError::DataTooLong => Refusal::TooLarge,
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
        expires_at => alloc::format!(", refused after {}", utc_time(expires_at).as_str()),
    };

    alloc::format!("{rent}{expiry}")
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(ChecksOutputs::FIELDS, "solana.org/multisig.propose");
        assert_outputs(ChecksOutputs::FIELDS, "solana.org/multisig.addToBatch");
    }
}
