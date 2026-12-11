use anchor_lang::prelude::*;

pub const PAUSE_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_PAUSE_SEED;

/// The bunker program's pause, at the PDA of [`PAUSE_SEED`]. While `paused` holds, every `execute`
/// refuses. The pause authority signs its changes directly, with no intent.
#[account]
pub struct BunkerPauseV1 {
    pub pause_authority: Address,
    pub paused: PodBool,
}

const _: () = {
    assert!(core::mem::size_of::<BunkerPauseV1>() == 33);
    assert!(core::mem::align_of::<BunkerPauseV1>() == 1);
    assert!(core::mem::offset_of!(BunkerPauseV1, pause_authority) == 0);
    assert!(core::mem::offset_of!(BunkerPauseV1, paused) == 32);
};
