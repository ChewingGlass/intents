//! The admin instructions: `set_owner`, `configure`, `widen_scope`, `narrow_scope`, `add_vault` and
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

/// The bunker's own instructions that an intent may call. Every other call of the bunker, such as a
/// nested `execute`, stays refused.
pub(crate) const ADMIN_CALLS: [[u8; 8]; 6] = [
    discriminator(crate::instruction::SetOwner::DISCRIMINATOR),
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
    let [set_owner, configure, widen_scope, narrow_scope, add_vault, set_config_authority] = ADMIN_CALLS;
    assert!(!zero(set_owner) && !zero(configure) && !zero(widen_scope) && !zero(narrow_scope));
    assert!(!zero(add_vault) && !zero(set_config_authority));
};

const fn zero(bytes: [u8; 8]) -> bool {
    matches!(bytes, [0, 0, 0, 0, 0, 0, 0, 0])
}

/// Whether `signer` may call an admin instruction of `bunker`: vault `vault_index` of the bunker
/// while it has no config authority, or else the config authority.
pub(crate) fn admits(bunker: &Bunker, signer: &Address, vault_index: u8) -> bool {
    match bunker.config_authority() {
        ConfigAuthority::Owner => {
            let seeds = [VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&vault_index)];

            anchor_lang::find_program_address(&seeds, &crate::ID).0 == *signer
        }
        ConfigAuthority::Key(key) => key.0 == signer.to_bytes(),
    }
}

/// Moves the epoch and every lane after an admin change, so no text signed before it runs.
/// `instruction_data` is the call's data, discriminator first.
pub(crate) fn cancel_unexecuted_texts(bunker: &mut Bunker, instruction_data: &[u8]) {
    let nonces = bunker.nonces().after_admin_call(instruction_data);
    bunker.epoch = nonces.epoch;
    bunker.lanes = nonces.lanes;
}
