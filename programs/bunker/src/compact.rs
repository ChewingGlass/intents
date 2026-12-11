use alloc::vec::Vec;
use anchor_lang::prelude::*;
use sdp_intents_bunker_wire::{document_id, Invocation, VersionIds, VERSION_DOCUMENT_OFFSET};
use sdp_intents_inner_intent::{discriminator, REGISTRY};
use sdp_intents_spec::Implementation;

use crate::admin;
use crate::BunkerError;

pub(crate) struct ExpandedInvocation {
    pub(crate) check: Vec<u8>,
    pub(crate) own_calls: &'static [[u8; 8]],
}

pub(crate) fn expand(bytes: &[u8], accounts: &[AccountView]) -> Result<ExpandedInvocation> {
    let [_, _, _, _, interface, implementation, ..] = accounts else {
        return Err(BunkerError::WrongAccount.into());
    };
    let interface = document(interface, b"account:InterfaceV1")?;
    let implementation = document(implementation, b"account:ImplementationV1")?;
    let ids = VersionIds {
        interface: document_id(&interface).map_err(|_| BunkerError::BadData)?,
        implementation: document_id(&implementation).map_err(|_| BunkerError::BadData)?,
    };
    let implementation = Implementation::parse_published(&implementation).map_err(|_| BunkerError::BadData)?;
    let addresses =
        accounts.iter().map(|account| sdp_intents_spec::Address(account.address().to_bytes())).collect::<Vec<_>>();

    let check = Invocation::decode(bytes, &addresses)
        .and_then(|invocation| invocation.expand(ids, &discriminator(b"global:begin_inner_intent")))
        .map_err(|_| BunkerError::BadData)?;
    Ok(ExpandedInvocation { check, own_calls: admin::own_calls(&implementation) })
}

fn document<'a>(account: &'a AccountView, name: &[u8]) -> Result<pinocchio::account::Ref<'a, [u8]>> {
    require!(account.owner() == &REGISTRY, BunkerError::WrongAccount);
    let bytes = account.try_borrow()?;
    require!(bytes.get(..8) == Some(discriminator(name).as_slice()), BunkerError::WrongAccount);

    pinocchio::account::Ref::try_map(bytes, |bytes| bytes.get(VERSION_DOCUMENT_OFFSET..).ok_or(BunkerError::BadData))
        .map_err(|_| BunkerError::BadData.into())
}
