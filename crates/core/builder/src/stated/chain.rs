//! The engine's chain over the builder's accounts, each with a shared borrow of its data.

use alloc::vec::Vec;

use intents_engine::{AccountData, Chain};
use intents_spec::{Address, REGISTRY_PROGRAM};
use pinocchio::account::{AccountView, Ref};

use super::refusal::Stop;
use crate::account::ProgramAccount;

/// The registry's version account of an interface. Only `publish` writes the discriminator, after it
/// validates the document, so a reader can use `parse_published`.
pub struct InterfaceVersion;

impl ProgramAccount for InterfaceVersion {
    const OWNER: pinocchio::address::Address = pinocchio::address::Address::new_from_array(REGISTRY_PROGRAM.0);
    const DISCRIMINATOR: &'static [u8] = &[57, 128, 27, 73, 123, 154, 34, 182];
}

/// The registry's version account of an implementation, as [`InterfaceVersion`] holds an interface.
pub struct ImplementationVersion;

impl ProgramAccount for ImplementationVersion {
    const OWNER: pinocchio::address::Address = InterfaceVersion::OWNER;
    const DISCRIMINATOR: &'static [u8] = &[65, 167, 68, 231, 67, 72, 161, 41];
}

pub struct ViewChain<'a> {
    views: &'a [AccountView],
    data: Vec<Ref<'a, [u8]>>,
}

impl<'a> ViewChain<'a> {
    #[allow(clippy::disallowed_methods, reason = "the engine reads accounts of any program")]
    pub fn borrow(views: &'a [AccountView]) -> Result<Self, Stop> {
        let data = views.iter().map(AccountView::try_borrow).collect::<Result<Vec<_>, _>>()?;

        Ok(Self { views, data })
    }

    pub fn view(&self, address: &Address) -> Option<&'a AccountView> {
        self.views.iter().find(|view| view.address().as_ref() == address.0)
    }
}

impl Chain for ViewChain<'_> {
    #[allow(clippy::disallowed_methods, reason = "the engine reads the chain's state as it is, lamports included")]
    fn account(&self, address: &Address) -> Option<AccountData<'_>> {
        let position = self.views.iter().position(|view| view.address().as_ref() == address.0)?;
        let view = self.views.get(position)?;

        Some(AccountData {
            owner: bytemuck::try_from_bytes(view.owner().as_ref()).ok()?,
            data: self.data.get(position)?,
            // allow-account-check: the engine reads the balance of any account
            lamports: view.lamports(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_discriminators_are_anchors() {
        let discriminator = |name: &str| {
            let digest = solana_sha256_hasher::hash(alloc::format!("account:{name}").as_bytes()).to_bytes();

            digest.get(..8).map(<[u8]>::to_vec)
        };

        assert_eq!(discriminator("InterfaceV1"), Some(InterfaceVersion::DISCRIMINATOR.to_vec()));
        assert_eq!(discriminator("ImplementationV1"), Some(ImplementationVersion::DISCRIMINATOR.to_vec()));
    }
}
