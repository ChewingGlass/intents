use anchor_lang::prelude::*;

pub const DEFINITION_PAUSE_SEED: &[u8] = b"definition-pause";

/// The key that pauses and unpauses any interface or implementation, at the PDA of
/// [`DEFINITION_PAUSE_SEED`]. It is separate from the config, which has no spare bytes, and from
/// each interface's approve authority. The paused flag sits on each document's index.
#[account]
pub struct DefinitionPauseV1 {
    pub pause_authority: Address,
}

const _: () = assert!(core::mem::size_of::<DefinitionPauseV1>() == 32);
