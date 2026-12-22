//! The intent scratch account of one payer, in the layout of `intents_spec::registry::scratch`.
//! `begin_inner_intent` creates it at a new account that signs, such as a Squads transaction's
//! binding signer, and writes the guards there. `end_intent` evaluates the guards and closes it to
//! the payer after the span. A wallet that signs the transaction holds lamports, so it is never a
//! new account that a scratch account can take over.

use anchor_lang::prelude::*;
use intents_spec::registry::scratch::{IntentScratch, IntentScratchHeaderV1, INTENT_SCRATCH_HEADER_LEN};
use intents_spec::Address as SpecAddress;
use pinocchio::account::Ref;

use crate::error::RegistryError;
use crate::state::validated::{Layout, Validated};
use crate::state::wire::{PodU32, PodU64};

#[account]
pub struct IntentScratchV1 {
    pub version: u8,
    pub reserved: [u8; 3],
    pub payer: Address,
    pub slot: PodU64,
    pub guards_len: PodU32,
    pub text_len: PodU32,
}

const _: () = {
    assert!(core::mem::size_of::<IntentScratchV1>() == core::mem::size_of::<IntentScratchHeaderV1>());
    assert!(core::mem::align_of::<IntentScratchV1>() == 1);
    assert!(core::mem::offset_of!(IntentScratchV1, version) == core::mem::offset_of!(IntentScratchHeaderV1, version));
    assert!(core::mem::offset_of!(IntentScratchV1, reserved) == core::mem::offset_of!(IntentScratchHeaderV1, reserved));
    assert!(core::mem::offset_of!(IntentScratchV1, payer) == core::mem::offset_of!(IntentScratchHeaderV1, payer));
    assert!(core::mem::offset_of!(IntentScratchV1, slot) == core::mem::offset_of!(IntentScratchHeaderV1, slot));
    assert!(
        core::mem::offset_of!(IntentScratchV1, guards_len) == core::mem::offset_of!(IntentScratchHeaderV1, guards_len)
    );
    assert!(core::mem::offset_of!(IntentScratchV1, text_len) == core::mem::offset_of!(IntentScratchHeaderV1, text_len));
};

impl Layout for IntentScratchV1 {
    fn check(data: &[u8]) -> Result<()> {
        IntentScratch::parse(data).map_err(|_| RegistryError::WrongAccount)?;

        Ok(())
    }
}

pub type ScratchAccount = Validated<IntentScratchV1>;

impl Validated<IntentScratchV1> {
    pub fn payer(&self) -> Result<Address> {
        let data = self.data()?;
        let scratch = IntentScratch::parse(&data).map_err(|_| RegistryError::WrongAccount)?;

        Ok(Address::new_from_array(scratch.header.payer.0))
    }

    pub fn guards(&self) -> Result<Ref<'_, [u8]>> {
        Ref::try_map(self.data()?, |data| IntentScratch::parse(data).map(|scratch| scratch.guards).map_err(|_| ()))
            .map_err(|_| RegistryError::WrongAccount.into())
    }
}

/// The accounts of a scratch account that `begin_inner_intent` creates.
pub struct NewScratch<'v> {
    pub payer: &'v Signer,
    pub scratch: &'v Signer,
}

impl NewScratch<'_> {
    /// Creates the scratch account, which the payer funds, and writes `guards`. The text part stays
    /// empty.
    pub fn write(&self, guards: &[u8]) -> Result<()> {
        let header = IntentScratchHeaderV1::new(
            SpecAddress(self.payer.address().to_bytes()),
            Clock::get()?.slot,
            guards.len(),
            0,
        )
        .ok_or(ProgramError::ArithmeticOverflow)?;
        let space = header.account_len().ok_or(ProgramError::ArithmeticOverflow)?;
        let lamports = Rent::get()?.try_minimum_balance(space)?;
        let created = pinocchio_system::instructions::CreateAccount {
            from: self.payer.account(),
            to: self.scratch.account(),
            lamports,
            space: u64::try_from(space).map_err(|_| ProgramError::ArithmeticOverflow)?,
            owner: &crate::ID,
        };
        created.invoke()?;

        let mut view = *self.scratch.account();
        let mut data = view.try_borrow_mut()?;
        let (fixed, rest) = data.split_at_mut_checked(INTENT_SCRATCH_HEADER_LEN).ok_or(RegistryError::WrongAccount)?;
        let (discriminator, fixed) = fixed.split_at_mut(8);
        discriminator.copy_from_slice(IntentScratchV1::DISCRIMINATOR);
        fixed.copy_from_slice(bytemuck::bytes_of(&header));
        rest.get_mut(..guards.len()).ok_or(RegistryError::WrongAccount)?.copy_from_slice(guards);

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_the_spec_layout() {
        assert_eq!(IntentScratchV1::DISCRIMINATOR, intents_spec::registry::scratch::INTENT_SCRATCH_DISCRIMINATOR);
        assert_eq!(8 + core::mem::size_of::<IntentScratchV1>(), INTENT_SCRATCH_HEADER_LEN);
    }
}
