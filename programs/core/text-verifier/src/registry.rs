//! The registry checks that render the text of an intent: `check_render_v1` and `check_direct_v1`.
//! Each one takes the tail of `Verify` as its accounts, in order, readonly and unsigned, and returns
//! the registry part of the text as its return data. Neither check writes an account.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_spec::registry::checks::{check_direct_head, check_render_head, BundleForm, TextChecks};
use intents_spec::Address as SpecAddress;
use intents_vector_text::calls::ExecuteCall;
use intents_vector_text::VectorTextError;
use intents_vector_text::REGISTRY;
use pinocchio::cpi::{get_return_data, invoke_signed_with_slice};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::VerifierProgram;

/// The accounts after `RegistryAccounts`, whose constraints hold: the verifier runs, and the program
/// is the registry.
pub fn registry_tail<P: VerifierProgram>(accounts: &[AccountView]) -> Result<&[AccountView]> {
    P::RegistryAccounts::try_accounts(&P::ID, accounts, &[])?;

    accounts.get(P::RegistryAccounts::HEADER_SIZE..).ok_or(ProgramError::NotEnoughAccountKeys)
}

/// The arguments that both checks take.
pub struct RegistryCheck<'a> {
    pub tail: &'a [AccountView],
    /// The system wallet, whose governing scope rules the text.
    pub principal: &'a Address,
}

impl RegistryCheck<'_> {
    /// The registry part of the text of the one `execute` that the `Passthrough` runs later in this
    /// transaction. The text pass leaves to that `execute` the checks that it repeats.
    pub fn render(&self, call: &ExecuteCall, form: BundleForm) -> Result<Vec<u8>> {
        self.render_under(TextChecks::WithItsExecute, call.indexed(), form)
    }

    /// The text of calls that are not one `execute`, under every check. The registry refuses them.
    pub fn render_fully(&self, calls: &[u8], form: BundleForm) -> Result<Vec<u8>> {
        self.render_under(TextChecks::Everything, calls, form)
    }

    /// The registry part of the text of a direct op. `calls` is the `IndexedInstructions` of the
    /// `Passthrough` over the tail. `direct` is the borsh `DirectArgs` from the data of `Verify`, unread.
    pub fn direct(&self, calls: &[u8], authority: &Address, direct: &[u8]) -> Result<Vec<u8>> {
        let head = check_direct_head(&spec(self.principal), &spec(authority), calls.len())
            .map_err(|_| ProgramError::InvalidInstructionData)?;

        self.invoke(&[&head[..], calls, direct].concat())
    }

    fn render_under(&self, checks: TextChecks, calls: &[u8], form: BundleForm) -> Result<Vec<u8>> {
        let head = check_render_head(&spec(self.principal), form, checks, calls.len())
            .map_err(|_| ProgramError::InvalidInstructionData)?;

        self.invoke(&[&head[..], calls].concat())
    }

    /// Calls the check and reads the text that it returns. The runtime clears the return data when
    /// the registry starts, so data that names the registry is the text of this call.
    fn invoke(&self, data: &[u8]) -> Result<Vec<u8>> {
        let metas: Vec<InstructionAccount<'_>> =
            self.tail.iter().map(|view| InstructionAccount::readonly(view.address())).collect();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data };
        invoke_signed_with_slice(&instruction, self.tail, &[])?;

        let returned = get_return_data().ok_or(VectorTextError::NoRegistryText)?;
        require!(*returned.program_id() == REGISTRY, VectorTextError::NoRegistryText);

        Ok(returned.as_slice().to_vec())
    }
}

fn spec(address: &Address) -> SpecAddress {
    SpecAddress(address.to_bytes())
}
