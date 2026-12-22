//! The pause of the verifier. While it is set, the verifier refuses every intent and every relayed
//! cancel. An unpaid cancel never reads it. The upgrade authority creates it and names its admin.
//! The admin names the pause authority, which only sets the pause. The admin sets and clears it. `program!` stamps the
//! account, because Anchor ties its owner to `crate::ID`.

use anchor_lang::prelude::*;

pub const PAUSE_SEED: &[u8] = b"pause";

/// Refuses the zero address as a pause role, which no one could sign for.
#[inline]
pub fn require_key(key: &Address) -> Result<()> {
    require!(key != &Address::default(), ProgramError::InvalidArgument);

    Ok(())
}

/// An accounts struct at the start of some accounts, and the accounts after it.
pub struct Leading<'a, A> {
    pub accounts: A,
    pub remaining: &'a [AccountView],
}

impl<'a, A: TryAccounts> Leading<'a, A> {
    pub fn read(program_id: &Address, accounts: &'a [AccountView]) -> Result<Self> {
        let (parsed, ..) = A::try_accounts(program_id, accounts, &[])?;
        let remaining = accounts.get(A::HEADER_SIZE..).ok_or(ProgramError::NotEnoughAccountKeys)?;

        Ok(Self { accounts: parsed, remaining })
    }
}
