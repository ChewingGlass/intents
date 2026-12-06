//! The guard snapshot of one payer, at the PDA of `"snapshot"` and the payer, or at a new account
//! that signs. `verify_intent` creates it at the PDA before the span. A check that a program calls
//! before it runs an intent creates it at either. `assert_intent` evaluates it and closes it to the
//! payer after the span, in the same transaction. The account holds the payer, then the snapshot's
//! bytes (`sdp_intents_guards::Snapshot`).

use anchor_lang::prelude::*;
use pinocchio::account::Ref;
use sdp_intents_inner_intent::FreshAccount;
use sdp_intents_spec::{account_fixed, SNAPSHOT_SEED};

use crate::error::RegistryError;
use crate::state::validated::{Layout, Validated};

#[account]
pub struct GuardSnapshotV1 {
    pub payer: Address,
}

/// The discriminator and the fixed part.
pub const FIXED_LEN: usize = 8 + core::mem::size_of::<GuardSnapshotV1>();

/// The account is the fixed part and at least the snapshot's version and account count.
impl Layout for GuardSnapshotV1 {
    fn check(data: &[u8]) -> Result<()> {
        require!(data.len() > FIXED_LEN.saturating_add(1), RegistryError::WrongAccount);

        Ok(())
    }
}

pub type SnapshotAccount = Validated<GuardSnapshotV1>;

impl Validated<GuardSnapshotV1> {
    pub fn payer(&self) -> Result<Address> {
        Ok(account_fixed::<GuardSnapshotV1>(&self.data()?).ok_or(RegistryError::WrongAccount)?.payer)
    }

    pub fn snapshot(&self) -> Result<Ref<'_, [u8]>> {
        Ref::try_map(self.data()?, |data| data.get(FIXED_LEN..).ok_or(()))
            .map_err(|_| RegistryError::WrongAccount.into())
    }
}

/// The snapshot's address for `payer`, with its bump.
pub fn snapshot_address(payer: &Address) -> (Address, u8) {
    Address::find_program_address(&[SNAPSHOT_SEED, payer.as_ref()], &crate::ID)
}

/// Where a snapshot is created: the payer's PDA, or a new account that signs, such as a Squads
/// transaction's binding signer, which costs no address search.
pub enum NewSnapshot<'v> {
    /// The PDA of `"snapshot"` and the payer, with its canonical bump. The System program refuses
    /// any other account, because the registry signs for it with the payer's seeds.
    Pda { account: &'v AccountView, bump: u8 },
    /// A wallet that signs the transaction holds lamports, so it can never stand here and be closed
    /// to the payer.
    Fresh(FreshAccount<'v>),
}

impl NewSnapshot<'_> {
    /// Creates the snapshot of `payer`, which `payer` funds, and writes `bytes`. The System program
    /// refuses an account that exists already, so a snapshot that no `assert_intent` closed stops
    /// the next one. A PDA that someone funded is created with those lamports, which return to the
    /// payer when `assert_intent` closes it.
    pub fn write(&self, payer: &AccountView, bytes: &[u8]) -> Result<()> {
        let space = FIXED_LEN.checked_add(bytes.len()).ok_or(ProgramError::ArithmeticOverflow)?;

        let account = match self {
            Self::Pda { account, bump } => {
                let seeds: [&[u8]; 3] = [SNAPSHOT_SEED, payer.address().as_ref(), &[*bump]];
                anchor_lang::create_account_signed(payer, account, space, &crate::ID, &seeds)?;

                *account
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

                account
            }
        };

        let mut view = *account;
        let mut data = view.try_borrow_mut()?;
        let (fixed, rest) = data.split_at_mut_checked(FIXED_LEN).ok_or(RegistryError::WrongAccount)?;
        let (discriminator, owner) = fixed.split_at_mut(8);
        discriminator.copy_from_slice(GuardSnapshotV1::DISCRIMINATOR);
        owner.copy_from_slice(payer.address().as_ref());
        rest.copy_from_slice(bytes);

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_pinned() {
        assert_eq!(core::mem::size_of::<GuardSnapshotV1>(), 32);
        assert_eq!(FIXED_LEN, 40);
    }
}
