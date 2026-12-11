//! The admin instructions: `propose_owner`, `cancel_owner_proposal`, `configure`, `widen_scope`, `narrow_scope`, `add_vault` and
//! `set_config_authority`. Their only authority is the signer that [`admits`] accepts. A bunker
//! without a config authority accepts a vault of the bunker. A vault signs only through `execute`,
//! which runs an admin intent that the owner signed and calls the instruction as the vault
//! (`execution.rs`). The scope check applies to these intents as to any other. A bunker with a config
//! authority accepts only that key as a signer of the transaction, so an owner-signed admin intent
//! refuses, and a cold key or a Squads vault holds the bunker's configuration.

use anchor_lang::prelude::*;
use anchor_lang::Discriminator;
use sdp_intents_bunker_text::ConfigAuthority;

use crate::state::{Bunker, VAULT_SEED};
use crate::BunkerError;

#[cfg(kani)]
mod proofs;

/// The bunker's own instructions that an intent may call. Every other call of the bunker, such as a
/// nested `execute`, stays refused.
pub(crate) const ADMIN_CALLS: [[u8; 8]; 7] = [
    discriminator(crate::instruction::ProposeOwner::DISCRIMINATOR),
    discriminator(crate::instruction::CancelOwnerProposal::DISCRIMINATOR),
    discriminator(crate::instruction::Configure::DISCRIMINATOR),
    discriminator(crate::instruction::WidenScope::DISCRIMINATOR),
    discriminator(crate::instruction::NarrowScope::DISCRIMINATOR),
    discriminator(crate::instruction::AddVault::DISCRIMINATOR),
    discriminator(crate::instruction::SetConfigAuthority::DISCRIMINATOR),
];

/// An Anchor discriminator as a fixed array. Any other length gives zeros, which the assertion
/// below refuses at build time.
const fn discriminator(bytes: &[u8]) -> [u8; 8] {
    match *bytes {
        [a, b, c, d, e, f, g, h] => [a, b, c, d, e, f, g, h],
        _ => [0; 8],
    }
}

const _: () = {
    let [propose_owner, cancel_owner_proposal, configure, widen_scope, narrow_scope, add_vault, set_config_authority] =
        ADMIN_CALLS;
    assert!(!zero(propose_owner) && !zero(cancel_owner_proposal) && !zero(configure));
    assert!(!zero(widen_scope) && !zero(narrow_scope));
    assert!(!zero(add_vault) && !zero(set_config_authority));
};

const fn zero(bytes: [u8; 8]) -> bool {
    matches!(bytes, [0, 0, 0, 0, 0, 0, 0, 0])
}

/// Proof that a transaction signer may make an admin call: vault `vault_index` of the bunker while
/// it has no config authority, or else the config authority. [`admits`] makes the only one, from an
/// Anchor `Signer`. The writers of the owner and the config authority take one.
pub(crate) struct AdminApproved(());

/// Approves `signer` for an admin call of `bunker` (`AdminApproved`).
pub(crate) fn admits(bunker: &Bunker, signer: &Signer, vault_index: u8) -> Result<AdminApproved> {
    let approved = admitted(bunker.config_authority(), bunker.address(), signer.address(), vault_index);

    approved.ok_or(BunkerError::WrongAuthority.into())
}

fn admitted(config: ConfigAuthority, bunker: &Address, signer: &Address, vault_index: u8) -> Option<AdminApproved> {
    let allowed = match config {
        ConfigAuthority::Owner => {
            let seeds = [VAULT_SEED, bunker.as_ref(), core::slice::from_ref(&vault_index)];

            anchor_lang::find_program_address(&seeds, &crate::ID).0 == *signer
        }
        ConfigAuthority::Key(key) => key.0 == signer.to_bytes(),
    };

    allowed.then_some(AdminApproved(()))
}

/// Moves the epoch and every lane after an admin change or an owner change, so no text signed
/// before it runs. `call_data` names the change: an admin call's data, or the accepted commitment.
pub(crate) fn cancel_unexecuted_texts(bunker: &mut Bunker, call_data: &[u8]) {
    let nonces = bunker.nonces().after_admin_call(call_data);
    bunker.epoch = nonces.epoch;
    bunker.lanes = nonces.lanes;
}
