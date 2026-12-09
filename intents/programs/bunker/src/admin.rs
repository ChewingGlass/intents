//! The vault-signed admin instructions: `set_owner`, `configure`, `widen_scope`, `narrow_scope` and
//! `add_vault`. Their only authority is a signature of a vault of the bunker. A vault signs only
//! through `execute`, which runs an admin intent that the owner signed and calls the instruction
//! as the vault (`execution.rs`). The scope check applies to these intents as to any other.

use anchor_lang::Discriminator;

use crate::state::Bunker;

/// The bunker's own instructions that an intent may call. Every other call of the bunker, such as a
/// nested `execute`, stays refused.
pub(crate) const ADMIN_CALLS: [[u8; 8]; 5] = [
    discriminator(crate::instruction::SetOwner::DISCRIMINATOR),
    discriminator(crate::instruction::Configure::DISCRIMINATOR),
    discriminator(crate::instruction::WidenScope::DISCRIMINATOR),
    discriminator(crate::instruction::NarrowScope::DISCRIMINATOR),
    discriminator(crate::instruction::AddVault::DISCRIMINATOR),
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
    let [set_owner, configure, widen_scope, narrow_scope, add_vault] = ADMIN_CALLS;
    assert!(!zero(set_owner) && !zero(configure) && !zero(widen_scope) && !zero(narrow_scope) && !zero(add_vault));
};

const fn zero(bytes: [u8; 8]) -> bool {
    matches!(bytes, [0, 0, 0, 0, 0, 0, 0, 0])
}

/// Moves the epoch and every lane after an admin change, so no text signed before it runs.
/// `instruction_data` is the call's data, discriminator first.
pub(crate) fn cancel_unexecuted_texts(bunker: &mut Bunker, instruction_data: &[u8]) {
    let nonces = bunker.nonces().after_admin_call(instruction_data);
    bunker.epoch = nonces.epoch;
    bunker.lanes = nonces.lanes;
}
