//! Native SOL around a token instruction. Programs such as klend and Whirlpool take wrapped SOL, so a
//! build wraps the owner's lamports in the owner's wrapped SOL account before the instruction, and
//! unwraps them after it.
//!
//! The owner funds a new wrapped SOL account, and the close returns that rent to the owner in the
//! same transaction. So the owner's lamports change only by what the build wraps and unwraps, and the
//! rent payer funds nothing. The build closes only an account that it creates, because rule 3 of
//! `DESIGN.md` 4.5 refuses a close of an existing token account of a signer.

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

/// The owner's wrapped SOL account, as the build found it.
pub struct WrappedSol {
    account: Address,
    owner: Address,
    is_new: bool,
}

impl WrappedSol {
    /// A new account when no program created `account`. An existing account must be an SPL Token
    /// account of `owner` for wrapped SOL. The ATA program checks the address of a new account.
    pub fn read(account: &AccountView, owner: &Address) -> Result<Self, BuildError> {
        let is_new = match token_slot(account)? {
            Slot::Uninitialized => true,
            Slot::Initialized(token) if token.holds(owner, &WRAPPED_SOL, &TOKEN) => false,
            Slot::Initialized(_) | Slot::Foreign => return Err(BuildError::WrongAccounts),
        };

        Ok(Self { account: *account.address(), owner: *owner, is_new })
    }

    pub fn address(&self) -> &Address {
        &self.account
    }

    pub fn is_new(&self) -> bool {
        self.is_new
    }

    /// What the owner must hold to wrap `lamports`: those, and the rent of a new account until the
    /// close returns it.
    pub fn lamports_needed(&self, lamports: u64) -> Result<u64, BuildError> {
        let space = u64::try_from(TOKEN_ACCOUNT_LEN).map_err(|_| BuildError::TooLarge)?;
        let rent = if self.is_new { rent_exempt_minimum(space)? } else { 0 };

        lamports.checked_add(rent).ok_or(BuildError::TooLarge)
    }
}

impl Build<'_> {
    /// Creates a new wrapped SOL account, funded by its owner.
    pub fn open_wrapped_sol(&mut self, wrapped: &WrappedSol) -> Result<(), BuildError> {
        if !wrapped.is_new {
            return Ok(());
        }

        let funder = Meta::writable_signer(&wrapped.owner);

        self.create_associated_token_account_funded_by(funder, &wrapped.account, &wrapped.owner, &WRAPPED_SOL, &TOKEN)
    }

    /// Moves `lamports` from the owner into the account, then syncs its amount.
    pub fn wrap_sol(&mut self, wrapped: &WrappedSol, lamports: u64) -> Result<(), BuildError> {
        self.transfer_lamports(&wrapped.owner, &wrapped.account, lamports)?;
        self.instruction(&TOKEN, &[Meta::writable(&wrapped.account)], &[SYNC_NATIVE])
    }

    /// Closes a new account to its owner, which gets its wrapped SOL and its rent as lamports. An
    /// existing account stays open.
    pub fn close_wrapped_sol(&mut self, wrapped: &WrappedSol) -> Result<(), BuildError> {
        if !wrapped.is_new {
            return Ok(());
        }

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
