//! Native SOL around a token instruction. Programs such as klend and Whirlpool take wrapped SOL, so a
//! build wraps the owner's lamports in a temporary wrapped SOL account before the instruction, and
//! closes it to the owner after it.
//!
//! The account is at a seed of the owner and exists only inside the transaction. So the build is the
//! same whatever the owner's other accounts hold, and the guards see only the owner's SOL. Only the
//! owner can allocate the address. Lamports that someone sent to it first go to the owner with the
//! close. The owner funds the account, and the rent payer funds nothing.

use intents_engine::token::{self, TOKEN_ACCOUNT_LEN};
use pinocchio::address::Address;

use crate::address::from_spec;
use crate::programs::TOKEN;
use crate::system::{rent_exempt_minimum, CreateAccountWithSeed};
use crate::{Build, BuildError, Meta};

/// `So11111111111111111111111111111111111111112`, the native mint of SPL Token.
pub const WRAPPED_SOL: Address = from_spec(token::WRAPPED_SOL);

const SEED: &str = "intents-wrapped-sol";
const INITIALIZE_ACCOUNT_3: u8 = 18;
const CLOSE_ACCOUNT: u8 = 9;

/// How the owner holds a token that the build moves: in its token account of the mint, or as SOL
/// through a temporary wrapped SOL account.
pub enum Holding {
    Token,
    Sol(WrappedSol),
}

impl Holding {
    /// The account that the token instruction takes: `token_account`, or the wrapped SOL account.
    pub fn account<'a>(&'a self, token_account: &'a Address) -> &'a Address {
        match self {
            Self::Token => token_account,
            Self::Sol(wrapped) => &wrapped.account,
        }
    }
}

/// The owner's temporary wrapped SOL account.
pub struct WrappedSol {
    account: Address,
    owner: Address,
}

impl WrappedSol {
    pub fn of(owner: &Address) -> Result<Self, BuildError> {
        let account = seeded(owner)?.address()?;

        Ok(Self { account, owner: *owner })
    }

    pub fn address(&self) -> &Address {
        &self.account
    }

    /// What the owner must hold to wrap `lamports`: those, and the rent of the account until the
    /// close returns it.
    pub fn lamports_needed(&self, lamports: u64) -> Result<u64, BuildError> {
        lamports.checked_add(rent_exempt_minimum(token_account_space()?)?).ok_or(BuildError::TooLarge)
    }
}

fn token_account_space() -> Result<u64, BuildError> {
    u64::try_from(TOKEN_ACCOUNT_LEN).map_err(|_| BuildError::TooLarge)
}

fn seeded(owner: &Address) -> Result<CreateAccountWithSeed<'_>, BuildError> {
    Ok(CreateAccountWithSeed { base: owner, seed: SEED, space: token_account_space()?, owner: &TOKEN })
}

impl Build<'_> {
    /// Moves `lamports` and the rent from the owner to the account, allocates it, and makes it the
    /// owner's wrapped SOL account. It holds `lamports` and whatever the address held before.
    pub fn open_wrapped_sol(&mut self, wrapped: &WrappedSol, lamports: u64) -> Result<(), BuildError> {
        self.transfer_lamports(&wrapped.owner, &wrapped.account, wrapped.lamports_needed(lamports)?)?;
        self.allocate_with_seed(&seeded(&wrapped.owner)?)?;

        let initialize = [&[INITIALIZE_ACCOUNT_3][..], wrapped.owner.as_ref()].concat();

        self.instruction(&TOKEN, &[Meta::writable(&wrapped.account), Meta::readonly(&WRAPPED_SOL)], &initialize)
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
