//! A new account: no lamports, no data, and the System program owns it. A wallet that signs the
//! transaction holds lamports, so it is never one. So a key other than the principal may sign a
//! built instruction only for an account that nobody funded.

use anchor_lang::prelude::*;
use intents_builder::account::is_uninitialized;

#[derive(Clone, Copy)]
pub struct FreshAccount<'a>(&'a AccountView);

impl<'a> FreshAccount<'a> {
    /// A new account that signs the call.
    pub fn of(view: &'a AccountView) -> Option<Self> {
        Self::looks_new(view).filter(|view| Signer::load(*view.0).is_ok())
    }

    /// A new account by its content only. A check that the verifier calls by CPI reads every
    /// account as readonly and unsigned, so `execute` checks the signer flag later.
    #[allow(clippy::disallowed_methods, reason = "a new account is one that holds no lamports")]
    pub fn looks_new(view: &'a AccountView) -> Option<Self> {
        // allow-account-check: no account type proves an empty balance
        (is_uninitialized(view) && view.lamports() == 0).then_some(Self(view))
    }
}
