//! The registry checks that render the text of an intent: `check_render_v1` and `check_direct_v1`.
//! Each one takes the tail of `Verify` as its accounts, in order, readonly and unsigned. Neither
//! check writes an account, so the verifier acts only on whether the call succeeds.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_spec::registry::checks::{check_direct_data, check_render_data, BundleForm};
use intents_spec::Address as SpecAddress;
use intents_vector_text::REGISTRY;
use pinocchio::cpi::invoke_signed_with_slice;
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
    /// `IndexedInstructions` of the `Passthrough` calls over the tail.
    pub calls: &'a [u8],
    pub text: &'a [u8],
}

impl RegistryCheck<'_> {
    pub fn render(&self, form: BundleForm) -> Result<()> {
        let data = check_render_data(&spec(self.principal), form, self.calls, self.text)
            .map_err(|_| ProgramError::InvalidInstructionData)?;

        self.invoke(&data)
    }

    /// `direct` is the borsh `DirectArgs` from the data of `Verify`, unread.
    pub fn direct(&self, authority: &Address, direct: &[u8]) -> Result<()> {
        let data = check_direct_data(&spec(self.principal), &spec(authority), self.calls, self.text, direct)
            .map_err(|_| ProgramError::InvalidInstructionData)?;

        self.invoke(&data)
    }

    fn invoke(&self, data: &[u8]) -> Result<()> {
        let metas: Vec<InstructionAccount<'_>> =
            self.tail.iter().map(|view| InstructionAccount::readonly(view.address())).collect();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data };

        invoke_signed_with_slice(&instruction, self.tail, &[])
    }
}

fn spec(address: &Address) -> SpecAddress {
    SpecAddress(address.to_bytes())
}
