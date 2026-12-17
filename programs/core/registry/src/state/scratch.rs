//! The intent scratch account of one payer, in the layout of `intents_spec::registry::scratch`. A begin
//! call creates it at the PDA of `"intent_scratch"` and the payer, or at a new account that signs.
//! It refuses a scratch account that a begin call of the same slot wrote, so its bytes always come
//! from a begin call of this transaction. `end_intent` evaluates the guards and closes it to the
//! payer after the span.
//!
//! A scratch account from an earlier slot belongs to a transaction that ended, so no `end_intent`
//! can close it any more. The next begin call at that PDA closes it to its payer with no guard
//! evaluation ([`ScratchSlot`]). So a scratch account that no `end_intent` closed stops the PDA for
//! at most the rest of its slot.

use anchor_lang::prelude::*;
use intents_inner_intent::FreshAccount;
use intents_spec::registry::scratch::{
    IntentScratch, IntentScratchHeaderV1, INTENT_SCRATCH_HEADER_LEN, INTENT_SCRATCH_SEED,
};
use intents_spec::Address as SpecAddress;
use pinocchio::account::Ref;

use crate::error::RegistryError;
use crate::state::validated::{Layout, Validated};
use crate::state::wire::{PodU32, PodU64};
use crate::state::{close, spec_address};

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

/// The scratch account's address for `payer`, with its bump.
pub fn scratch_address(payer: &Address) -> Result<(Address, u8)> {
    let seeds: &[&[u8]] = &[INTENT_SCRATCH_SEED, payer.as_ref()];
    let found = intents_engine::find_program_address_and_bump(seeds, &spec_address(&crate::ID))
        .ok_or(RegistryError::WrongAccount)?;

    Ok((Address::new_from_array(found.address.0), found.bump))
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
    Pda(PdaScratch<'v>),
    /// A wallet that signs the transaction holds lamports, so it can never stand here and be closed
    /// to the payer.
    Fresh(FreshAccount<'v>),
}

/// The PDA of `"intent_scratch"` and the payer, with its canonical bump. The System program refuses
/// any other account, because the registry signs for it with the payer's seeds.
pub struct PdaScratch<'v> {
    account: &'v AccountView,
    bump: u8,
}

impl<'v> PdaScratch<'v> {
    pub fn new(account: &'v AccountView, bump: u8) -> Self {
        Self { account, bump }
    }
}

/// What a begin call finds at the payer's scratch PDA. [`ScratchSlot::read`] is its one
/// constructor, and [`PdaScratch`] reads it in the call that creates the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScratchSlot {
    /// No account, or one that someone only funded.
    Empty,
    /// A scratch account that a begin call of an earlier slot wrote for `payer`.
    Stale { payer: Address },
    /// A scratch account that a begin call of this slot wrote.
    Live,
}

impl ScratchSlot {
    /// Any other account at the PDA is refused. Only a begin call creates an account there.
    pub fn read(account: &AccountView, current_slot: u64) -> Result<Self> {
        if account.owned_by(&SYSTEM_PROGRAM) && account.data_len() == 0 {
            return Ok(Self::Empty);
        }

        require!(account.owned_by(&crate::ID), RegistryError::ScratchExists);

        let data = account.try_borrow()?;
        let header = IntentScratch::parse(&data).map_err(|_| RegistryError::ScratchExists)?.header;

        match header.slot.get() < current_slot {
            true => Ok(Self::Stale { payer: Address::new_from_array(header.payer.0) }),
            false => Ok(Self::Live),
        }
    }
}

impl NewScratch<'_> {
    /// Creates the scratch account of `payer`, which `payer` funds, and writes `contents`. A PDA
    /// that someone only funded is created with those lamports, which return to the payer at
    /// `end_intent`.
    pub fn write(&self, payer: &AccountView, contents: &ScratchContents<'_>) -> Result<()> {
        let header = IntentScratchHeaderV1::new(
            SpecAddress(payer.address().to_bytes()),
            Clock::get()?.slot,
            contents.guards.len(),
            contents.text.len(),
        )
        .ok_or(ProgramError::ArithmeticOverflow)?;
        let space = header.account_len().ok_or(ProgramError::ArithmeticOverflow)?;
        let account = self.create(payer, space, header.slot.get())?;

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

    fn create(&self, payer: &AccountView, space: usize, current_slot: u64) -> Result<&AccountView> {
        match self {
            Self::Pda(pda) => {
                pda.reclaim(payer, current_slot)?;

                let seeds: [&[u8]; 3] = [INTENT_SCRATCH_SEED, payer.address().as_ref(), &[pda.bump]];
                anchor_lang::create_account_signed(payer, pda.account, space, &crate::ID, &seeds)?;

                Ok(pda.account)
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

impl PdaScratch<'_> {
    /// Leaves the PDA empty for a new scratch account. A stale one goes to the payer that its
    /// header records, which is `payer`, because the PDA derives from the payer that a begin call
    /// records.
    fn reclaim(&self, payer: &AccountView, current_slot: u64) -> Result<()> {
        match ScratchSlot::read(self.account, current_slot)? {
            ScratchSlot::Empty => Ok(()),
            ScratchSlot::Stale { payer: recorded } => {
                require!(recorded == *payer.address(), RegistryError::WrongAccount);

                let (mut stale, mut recipient) = (*self.account, *payer);
                close(&mut stale, &mut recipient)
            }
            ScratchSlot::Live => Err(RegistryError::ScratchExists.into()),
        }
    }
}

const SYSTEM_PROGRAM: Address = Address::new_from_array([0; 32]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_the_spec_layout() {
        assert_eq!(IntentScratchV1::DISCRIMINATOR, intents_spec::registry::scratch::INTENT_SCRATCH_DISCRIMINATOR);
        assert_eq!(8 + core::mem::size_of::<IntentScratchV1>(), INTENT_SCRATCH_HEADER_LEN);
    }
}
