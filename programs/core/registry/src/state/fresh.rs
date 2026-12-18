//! A new account: no lamports, no data, and the System program owns it. A wallet that signs the
//! transaction holds lamports, so it is never one. So a key other than the principal may sign a
//! built instruction only for an account that nobody funded.

use anchor_lang::prelude::*;

#[derive(Clone, Copy)]
pub struct FreshAccount<'a>(&'a AccountView);

impl<'a> FreshAccount<'a> {
    /// A new account that signs the call. `execute` and `begin_inner_intent` check the flag.
    pub fn of(view: &'a AccountView) -> Option<Self> {
        Self::looks_new(view).filter(|_| view.is_signer())
    }

    /// A new account by its content only. A check that the verifier calls by CPI reads every
    /// account as readonly and unsigned, so `execute` checks the signer flag later.
    #[allow(clippy::disallowed_methods, reason = "a new account is one that holds no lamports")]
    pub fn looks_new(view: &'a AccountView) -> Option<Self> {
        let empty = view.lamports() == 0 && view.data_len() == 0 && view.owned_by(&SYSTEM_PROGRAM);

        empty.then_some(Self(view))
    }

    pub fn view(&self) -> &'a AccountView {
        self.0
    }
}

const SYSTEM_PROGRAM: Address = Address::new_from_array([0; 32]);
