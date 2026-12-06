//! The accounts that may sign an instruction of the span (`DESIGN.md`, 4.7). The calling program
//! signs for its PDA. Any other key that signs is a signer of the outer transaction, such as a
//! relayer that pays its fee, so its signature must give the span nothing that someone funded. Only
//! a new account qualifies: the span can create it, and nobody else has put anything in it.

use alloc::vec::Vec;

use pinocchio::{AccountView, Address};

use crate::InnerError;

/// An account that signs and is new: it holds no lamports and no data, and the System program owns
/// it. A wallet that signs the transaction holds lamports, so it is never one. The registry writes a
/// snapshot only to the payer's PDA or to one of these.
#[derive(Clone, Copy)]
pub struct FreshAccount<'a>(&'a AccountView);

impl<'a> FreshAccount<'a> {
    #[allow(clippy::disallowed_methods, reason = "a new account is one that holds no lamports")]
    pub fn of(view: &'a AccountView) -> Option<Self> {
        let fresh = view.is_signer() && view.lamports() == 0 && view.data_len() == 0 && view.owned_by(&SYSTEM_PROGRAM);

        fresh.then_some(Self(view))
    }

    pub fn address(&self) -> &Address {
        self.0.address()
    }

    pub fn view(&self) -> &'a AccountView {
        self.0
    }
}

const SYSTEM_PROGRAM: Address = Address::new_from_array([0; 32]);

/// The keys that sign the span's instructions: the PDA, and new accounts. [`SpanSigners::of`] is
/// its one constructor, so a key of the outer transaction that holds lamports never signs.
pub(crate) struct SpanSigners<'a> {
    pda: Address,
    fresh: Vec<FreshAccount<'a>>,
}

impl<'a> SpanSigners<'a> {
    /// `signers` are the accounts that the span's instructions name as signers, before any runs.
    pub(crate) fn of(pda: Address, signers: impl Iterator<Item = &'a AccountView>) -> Result<Self, InnerError> {
        let fresh = signers
            .filter(|view| *view.address() != pda)
            .map(|view| FreshAccount::of(view).ok_or(InnerError::SignerNotNew))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self { pda, fresh })
    }

    pub(crate) fn signs(&self, address: &Address) -> bool {
        *address == self.pda || self.fresh.iter().any(|fresh| fresh.address() == address)
    }
}
