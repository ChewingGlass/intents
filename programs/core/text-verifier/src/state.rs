//! The pause of the verifier. While it is set, the verifier refuses every intent and every relayed
//! cancel. An unpaid cancel never reads it. The upgrade authority creates it and names its admin.
//! The admin names the pause authority, which only sets the pause. The admin sets and clears it. `program!` stamps the
//! account, because Anchor ties its owner to `crate::ID`.

use anchor_lang::prelude::*;

use crate::VerifierProgram;

pub const PAUSE_SEED: &[u8] = b"pause";

/// Refuses the zero address as a pause role, which no one could sign for.
#[inline]
pub fn require_key(key: &Address) -> Result<()> {
    require!(key != &Address::default(), ProgramError::InvalidArgument);

    Ok(())
}

/// An accounts struct after the program's pause, and the accounts after both.
pub struct AfterPause<'a, A> {
    pub accounts: A,
    pub remaining: &'a [AccountView],
}

impl<'a, A: TryAccounts> AfterPause<'a, A> {
    /// Checks the pause at the start of `accounts`, then `A`, as one struct that starts with the
    /// pause checks them.
    pub fn read<P: VerifierProgram>(accounts: &'a [AccountView]) -> Result<Self> {
        let (pause, rest) = accounts.split_first().ok_or(ErrorCode::AccountNotEnoughKeys)?;
        require!(rest.len() >= A::HEADER_SIZE, ErrorCode::AccountNotEnoughKeys);

        P::require_running(core::slice::from_ref(pause))?;
        let (parsed, _, _) = A::try_accounts(&P::ID, rest, &[])?;
        let remaining = rest.get(A::HEADER_SIZE..).ok_or(ProgramError::NotEnoughAccountKeys)?;

        Ok(Self { accounts: parsed, remaining })
    }
}
