//! The intent scratch account of one payer, in the layout of `sdp_intents_spec::scratch`. A begin
//! call creates it at the PDA of `"intent_scratch"` and the payer, or at a new account that signs,
//! and refuses an account that exists. So its bytes always come from a begin call of this
//! transaction. `end_intent` evaluates the guards and closes it to the payer after the span.

use anchor_lang::prelude::*;
use pinocchio::account::Ref;
use sdp_intents_inner_intent::FreshAccount;
use sdp_intents_spec::scratch::{IntentScratch, IntentScratchHeaderV1, INTENT_SCRATCH_HEADER_LEN, INTENT_SCRATCH_SEED};
use sdp_intents_spec::Address as SpecAddress;

use crate::error::RegistryError;
use crate::state::validated::{Layout, Validated};
use crate::state::wire::PodU32;

#[account]
pub struct IntentScratchV1 {
    pub version: u8,
    pub reserved: [u8; 3],
    pub payer: Address,
    pub guards_len: PodU32,
    pub text_len: PodU32,
}

const _: () = {
    assert!(core::mem::size_of::<IntentScratchV1>() == core::mem::size_of::<IntentScratchHeaderV1>());
    assert!(core::mem::offset_of!(IntentScratchV1, payer) == core::mem::offset_of!(IntentScratchHeaderV1, payer));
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

/// The scratch account's address for `payer`, with its bump.
pub fn scratch_address(payer: &Address) -> (Address, u8) {
    Address::find_program_address(&[INTENT_SCRATCH_SEED, payer.as_ref()], &crate::ID)
}

/// What a begin call writes: the guards, empty when the intent turns its assertions off, and the
/// intent's part of the text, empty for a top-level `begin_intent`.
pub struct ScratchContents<'b> {
    pub guards: &'b [u8],
    pub text: &'b [u8],
}

/// Where a scratch account is created: the payer's PDA, or a new account that signs, such as a
/// Squads transaction's binding signer, which costs no address search.
pub enum NewScratch<'v> {
    /// The PDA of `"intent_scratch"` and the payer, with its canonical bump. The System program
    /// refuses any other account, because the registry signs for it with the payer's seeds.
    Pda { account: &'v AccountView, bump: u8 },
    /// A wallet that signs the transaction holds lamports, so it can never stand here and be closed
    /// to the payer.
    Fresh(FreshAccount<'v>),
}

impl NewScratch<'_> {
    /// Creates the scratch account of `payer`, which `payer` funds, and writes `contents`. An
    /// account that holds data or that another program owns exists, and the call fails, so a
    /// scratch account that no `end_intent` closed stops the next begin call. A PDA that someone
    /// only funded is created with those lamports, which return to the payer at `end_intent`.
    pub fn write(&self, payer: &AccountView, contents: &ScratchContents<'_>) -> Result<()> {
        let header = IntentScratchHeaderV1::new(
            SpecAddress(payer.address().to_bytes()),
            contents.guards.len(),
            contents.text.len(),
        )
        .ok_or(ProgramError::ArithmeticOverflow)?;
        let space = header.account_len().ok_or(ProgramError::ArithmeticOverflow)?;
        let account = self.create(payer, space)?;

        let mut view = *account;
        let mut data = view.try_borrow_mut()?;
        let (fixed, rest) = data.split_at_mut_checked(INTENT_SCRATCH_HEADER_LEN).ok_or(RegistryError::WrongAccount)?;
        let (guards, text) = rest.split_at_mut_checked(contents.guards.len()).ok_or(RegistryError::WrongAccount)?;
        let (discriminator, fixed) = fixed.split_at_mut(8);
        discriminator.copy_from_slice(IntentScratchV1::DISCRIMINATOR);
        fixed.copy_from_slice(bytemuck::bytes_of(&header));
        guards.copy_from_slice(contents.guards);
        text.copy_from_slice(contents.text);

        Ok(())
    }

    fn create(&self, payer: &AccountView, space: usize) -> Result<&AccountView> {
        match self {
            Self::Pda { account, bump } => {
                require!(account.owned_by(&SYSTEM_PROGRAM) && account.data_len() == 0, RegistryError::ScratchExists);

                let seeds: [&[u8]; 3] = [INTENT_SCRATCH_SEED, payer.address().as_ref(), &[*bump]];
                anchor_lang::create_account_signed(payer, account, space, &crate::ID, &seeds)?;

                Ok(*account)
            }
            Self::Fresh(fresh) => {
                let account = fresh.view();
                let lamports = Rent::get()?.try_minimum_balance(space)?;
                let space = u64::try_from(space).map_err(|_| ProgramError::ArithmeticOverflow)?;
                pinocchio_system::instructions::CreateAccount {
                    from: payer,
                    to: account,
                    lamports,
                    space,
                    owner: &crate::ID,
                }
                .invoke()?;

                Ok(account)
            }
        }
    }
}

const SYSTEM_PROGRAM: Address = Address::new_from_array([0; 32]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_the_spec_layout() {
        assert_eq!(IntentScratchV1::DISCRIMINATOR, sdp_intents_spec::scratch::INTENT_SCRATCH_DISCRIMINATOR);
        assert_eq!(8 + core::mem::size_of::<IntentScratchV1>(), INTENT_SCRATCH_HEADER_LEN);
    }
}
