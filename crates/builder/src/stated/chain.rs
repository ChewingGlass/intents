//! The engine's chain over the builder's accounts, each with a shared borrow of its data.

use alloc::vec::Vec;

use pinocchio::account::{AccountView, Ref};
use sdp_intents_engine::{AccountData, Chain};
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{Address, REGISTRY_PROGRAM, VERSION_HEADER_LEN};

use super::refusal::{Refusal, Stop};

/// The Anchor discriminators of the registry's `InterfaceV1` and `ImplementationV1` version accounts.
const INTERFACE_VERSION: [u8; 8] = [57, 128, 27, 73, 123, 154, 34, 182];
const IMPLEMENTATION_VERSION: [u8; 8] = [65, 167, 68, 231, 67, 72, 161, 41];

pub struct ViewChain<'a> {
    views: &'a [AccountView],
    data: Vec<Ref<'a, [u8]>>,
}

impl<'a> ViewChain<'a> {
    pub fn borrow(views: &'a [AccountView]) -> Result<Self, Stop> {
        let data = views.iter().map(AccountView::try_borrow).collect::<Result<Vec<_>, _>>()?;

        Ok(Self { views, data })
    }

    pub fn view(&self, address: &Address) -> Option<&'a AccountView> {
        self.views.iter().find(|view| view.address().as_ref() == address.0)
    }

    /// The document in a version account of `kind` that the registry owns. Only `publish` writes the
    /// discriminator, after it validates the document, so the reader can use `parse_published`.
    pub fn version(&self, address: &pinocchio::address::Address, kind: DocumentKind) -> Result<&[u8], Refusal> {
        let position = self.views.iter().position(|view| view.address() == address).ok_or(Refusal::NotAVersion)?;
        let view = self.views.get(position).ok_or(Refusal::NotAVersion)?;
        let data = self.data.get(position).ok_or(Refusal::NotAVersion)?;
        let discriminator = match kind {
            DocumentKind::Interface => INTERFACE_VERSION,
            DocumentKind::Implementation => IMPLEMENTATION_VERSION,
            DocumentKind::Circuit | DocumentKind::Intent => return Err(Refusal::NotAVersion),
        };

        if view.owner().as_array() != &REGISTRY_PROGRAM.0 || !data.starts_with(&discriminator) {
            return Err(Refusal::NotAVersion);
        }

        data.get(VERSION_HEADER_LEN..).ok_or(Refusal::NotAVersion)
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

        assert_eq!(discriminator("InterfaceV1"), Some(INTERFACE_VERSION.to_vec()));
        assert_eq!(discriminator("ImplementationV1"), Some(IMPLEMENTATION_VERSION.to_vec()));
    }
}
