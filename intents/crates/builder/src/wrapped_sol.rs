//! Native SOL around a token instruction. Programs such as klend and Whirlpool take wrapped SOL, so a
//! build wraps the owner's lamports in the owner's wrapped SOL account before the instruction, and
//! unwraps them after it.
//!
//! The build creates the owner's wrapped SOL account idempotently, funded by the owner, and always
//! closes it to the owner, so the build is the same whether or not the account exists. The guards
//! count a wrapped SOL account's lamports in its owner's SOL (`DESIGN.md` 4.5), so closing one that
//! someone created first, or that already held wrapped SOL, pays all of it to the owner. The rent
//! payer funds nothing.

use pinocchio::account::AccountView;
use pinocchio::address::Address;
use sdp_intents_engine::token::{self, TOKEN_ACCOUNT_LEN};

use crate::account::Slot;
use crate::programs::TOKEN;
use crate::system::rent_exempt_minimum;
use crate::token::token_slot;
use crate::{Build, BuildError, Meta};

/// `So11111111111111111111111111111111111111112`, the native mint of SPL Token.
pub const WRAPPED_SOL: Address = Address::new_from_array(token::WRAPPED_SOL.0);

const CLOSE_ACCOUNT: u8 = 9;
const SYNC_NATIVE: u8 = 17;

/// How the owner holds a token that the build moves: in its token account of the mint, or as SOL
/// through its wrapped SOL account.
pub enum Holding {
    Token,
    Sol(WrappedSol),
}

/// The owner's wrapped SOL account.
pub struct WrappedSol {
    account: Address,
    owner: Address,
}

impl WrappedSol {
    /// An account that no program created, or an SPL Token account of `owner` for wrapped SOL with
    /// no delegate and no close authority, which the build can close to the owner. The ATA program
    /// checks the address.
    pub fn read(account: &AccountView, owner: &Address) -> Result<Self, BuildError> {
        match token_slot(account)? {
            Slot::Uninitialized => {}
            Slot::Initialized(token) if token.is_closable_wrapped_sol_of(owner) => {}
            Slot::Initialized(_) | Slot::Foreign => return Err(BuildError::WrongAccounts),
        }

        Ok(Self { account: *account.address(), owner: *owner })
    }

    pub fn address(&self) -> &Address {
        &self.account
    }

    /// What the owner must hold to wrap `lamports`: those, and the rent of the account until the
    /// close returns it. It counts the rent whether or not the account exists, so the refusal is
    /// the same for a plan and its transaction.
    pub fn lamports_needed(&self, lamports: u64) -> Result<u64, BuildError> {
        let space = u64::try_from(TOKEN_ACCOUNT_LEN).map_err(|_| BuildError::TooLarge)?;

        lamports.checked_add(rent_exempt_minimum(space)?).ok_or(BuildError::TooLarge)
    }
}

impl Build<'_> {
    /// Creates the wrapped SOL account idempotently, funded by its owner.
    pub fn open_wrapped_sol(&mut self, wrapped: &WrappedSol) -> Result<(), BuildError> {
        let funder = Meta::writable_signer(&wrapped.owner);

        self.create_associated_token_account_funded_by(funder, &wrapped.account, &wrapped.owner, &WRAPPED_SOL, &TOKEN)
    }

    /// Moves `lamports` from the owner into the account, then syncs its amount.
    pub fn wrap_sol(&mut self, wrapped: &WrappedSol, lamports: u64) -> Result<(), BuildError> {
        self.transfer_lamports(&wrapped.owner, &wrapped.account, lamports)?;
        self.instruction(&TOKEN, &[Meta::writable(&wrapped.account)], &[SYNC_NATIVE])
    }

    /// Closes the account to its owner, which gets all its wrapped SOL and its rent as lamports.
    pub fn close_wrapped_sol(&mut self, wrapped: &WrappedSol) -> Result<(), BuildError> {
        let accounts = [Meta::writable(&wrapped.account), Meta::writable(&wrapped.owner), Meta::signer(&wrapped.owner)];

        self.instruction(&TOKEN, &accounts, &[CLOSE_ACCOUNT])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wrapped_sol_constant_is_its_address() {
        assert_eq!(WRAPPED_SOL, Address::from_str_const("So11111111111111111111111111111111111111112"));
    }
}
