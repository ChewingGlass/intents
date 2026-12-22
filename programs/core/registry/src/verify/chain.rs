//! The engine's [`Chain`] over the accounts of the instruction. An account that the instruction
//! does not pass is missing, so one `resolve` completes or fails.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{AccountData, Chain};
use pinocchio::account::Ref;

/// The accounts after the fixed ones, with a shared borrow of the data of each. Nothing in
/// `begin_intent` writes an account, and a readonly CPI accepts a shared borrow.
pub struct PassedAccounts<'a> {
    pub views: &'a [AccountView],
    data: Vec<Option<Ref<'a, [u8]>>>,
}

impl<'a> PassedAccounts<'a> {
    pub fn borrow(views: &'a [AccountView]) -> Result<Self> {
        Self::borrow_except(views, None)
    }

    /// Leaves the account at `unborrowed` without a borrow, so that the builder can write it. The
    /// chain then holds no data for that account.
    pub fn borrow_except(views: &'a [AccountView], unborrowed: Option<usize>) -> Result<Self> {
        #[allow(clippy::disallowed_methods, reason = "a recipe can name an account of any program")]
        let borrow = |(position, view): (usize, &'a AccountView)| match Some(position) == unborrowed {
            true => Ok(None),
            false => view.try_borrow().map(Some),
        };

        let data = views.iter().enumerate().map(borrow).collect::<core::result::Result<Vec<_>, _>>()?;

        Ok(Self { views, data })
    }

    pub fn view(&self, address: &intents_spec::Address) -> Option<&'a AccountView> {
        self.views.iter().find(|view| view.address().as_ref() == address.0)
    }
}

impl Chain for PassedAccounts<'_> {
    fn account(&self, address: &intents_spec::Address) -> Option<AccountData<'_>> {
        let position = self.views.iter().position(|view| view.address().as_ref() == address.0)?;
        let view = self.views.get(position)?;
        let data = self.data.get(position)?.as_ref()?;

        Some(AccountData {
            #[allow(clippy::disallowed_methods, reason = "the engine reads the owner of any account")]
            owner: bytemuck::try_from_bytes(view.owner().as_ref()).ok()?,
            data,
            // allow-account-check: the engine reads any account that a recipe names
            lamports: view.lamports(),
        })
    }
}
