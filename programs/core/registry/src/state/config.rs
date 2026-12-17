use anchor_lang::prelude::*;

use crate::state::wire::PodBool;

/// The registry's own settings, at the PDA of `"config"`. While `organizations_gated` holds, only
/// `admin` creates organizations, so no one takes a name such as `solana` before its owner.
/// The pause authority only pauses. The pause admin pauses, unpauses, and replaces the pause
/// authority. The registry admin cannot change either role.
#[account]
pub struct RegistryConfigV1 {
    pub admin: Address,
    pub organizations_gated: PodBool,
    pub pause_authority: Address,
    pub pause_admin: Address,
}

const _: () = assert!(core::mem::size_of::<RegistryConfigV1>() == 97);
const _: () = assert!(core::mem::align_of::<RegistryConfigV1>() == 1);
const _: () = assert!(core::mem::offset_of!(RegistryConfigV1, admin) == 0);
const _: () = assert!(core::mem::offset_of!(RegistryConfigV1, organizations_gated) == 32);
const _: () = assert!(core::mem::offset_of!(RegistryConfigV1, pause_authority) == 33);
const _: () = assert!(core::mem::offset_of!(RegistryConfigV1, pause_admin) == 65);
