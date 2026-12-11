use anchor_lang::prelude::*;

use crate::state::wire::PodBool;

/// The registry's own settings, at the PDA of `"config"`. While `organizations_gated` holds, only
/// `admin` creates organizations, so no one takes a name such as `solana` before its owner.
/// `pause_authority` pauses and unpauses any interface or implementation. Only the pause authority
/// moves it, so a stolen admin key cannot undo a pause.
#[account]
pub struct RegistryConfigV1 {
    pub admin: Address,
    pub organizations_gated: PodBool,
    pub pause_authority: Address,
}

const _: () = assert!(core::mem::size_of::<RegistryConfigV1>() == 65);
const _: () = assert!(core::mem::align_of::<RegistryConfigV1>() == 1);
const _: () = assert!(core::mem::offset_of!(RegistryConfigV1, organizations_gated) == 32);
const _: () = assert!(core::mem::offset_of!(RegistryConfigV1, pause_authority) == 33);
