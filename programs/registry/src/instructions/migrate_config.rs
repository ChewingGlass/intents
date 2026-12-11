//! Temporary. Moves the definition pause authority of devnet into the config, which gained the
//! `pause_authority` field. A later deploy removes it, together with `close_document_account`.
//!
//! Only the handler and its entry in `lib.rs` depend on `devnet`. The `#[program]` macro re-exports
//! the accounts struct of a handler without its `cfg`, so the struct stays in every build.

use anchor_lang::prelude::*;
use bytemuck::{Pod, Zeroable};
use sdp_intents_spec::account_fixed;

use crate::error::RegistryError;
use crate::state::config::RegistryConfigV1;
use crate::state::validated::{Layout, Validated};
use crate::state::wire::PodBool;
use crate::state::CONFIG_SEED;

pub const DEFINITION_PAUSE_SEED: &[u8] = b"definition-pause";

/// The config before `pause_authority`. It has the discriminator of [`RegistryConfigV1`].
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ConfigBeforePause {
    pub admin: Address,
    pub organizations_gated: PodBool,
}

const _: () = assert!(core::mem::size_of::<ConfigBeforePause>() == 33);

/// The deleted account that held the definition pause authority, at the PDA of
/// [`DEFINITION_PAUSE_SEED`].
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct DefinitionPauseV1 {
    pub pause_authority: Address,
}

const _: () = assert!(core::mem::size_of::<DefinitionPauseV1>() == 32);

/// The first 8 bytes of `sha256("account:DefinitionPauseV1")`.
pub const DEFINITION_PAUSE_DISCRIMINATOR: [u8; 8] = [228, 251, 122, 244, 52, 113, 73, 158];

const CONFIG_BEFORE_PAUSE_LEN: usize = 8 + core::mem::size_of::<ConfigBeforePause>();
const DEFINITION_PAUSE_LEN: usize = 8 + core::mem::size_of::<DefinitionPauseV1>();

impl Discriminator for ConfigBeforePause {
    const DISCRIMINATOR: &'static [u8] = RegistryConfigV1::DISCRIMINATOR;
}

/// A config of the new length fails here, so a second migration fails.
impl Layout for ConfigBeforePause {
    fn check(data: &[u8]) -> Result<()> {
        require!(data.len() == CONFIG_BEFORE_PAUSE_LEN, RegistryError::WrongAccount);

        Ok(())
    }
}

impl Discriminator for DefinitionPauseV1 {
    const DISCRIMINATOR: &'static [u8] = &DEFINITION_PAUSE_DISCRIMINATOR;
}

impl Layout for DefinitionPauseV1 {
    fn check(data: &[u8]) -> Result<()> {
        require!(data.len() == DEFINITION_PAUSE_LEN, RegistryError::WrongAccount);

        Ok(())
    }
}

/// The registry admin grows the config, pays its rent, copies the pause authority into it, and
/// takes the rent of the definition pause account.
#[derive(Accounts)]
pub struct MigrateConfig {
    #[account(mut, seeds = [CONFIG_SEED], bump)]
    pub config: Validated<ConfigBeforePause>,
    #[account(mut, address = fixed::<ConfigBeforePause>(&config)?.admin @ RegistryError::WrongAuthority)]
    pub admin: Signer,
    #[account(mut, seeds = [DEFINITION_PAUSE_SEED], bump, close = admin)]
    pub definition_pause: Validated<DefinitionPauseV1>,
    pub system_program: Program<System>,
}

#[cfg(feature = "devnet")]
pub fn migrate_config(ctx: &mut Context<MigrateConfig>) -> Result<()> {
    const MIGRATED_CONFIG_LEN: usize = 8 + core::mem::size_of::<RegistryConfigV1>();

    let pause_authority = fixed::<DefinitionPauseV1>(&ctx.accounts.definition_pause)?.pause_authority;

    let mut config = *ctx.accounts.config.as_ref();
    anchor_lang::realloc_account(&mut config, MIGRATED_CONFIG_LEN, ctx.accounts.admin.as_ref(), true)?;

    let mut migrated = crate::state::owned_fixed_mut::<RegistryConfigV1>(&mut config, RegistryConfigV1::DISCRIMINATOR)?;
    migrated.pause_authority = pause_authority;

    Ok(())
}

fn fixed<T: Layout + Pod>(account: &Validated<T>) -> Result<T> {
    account_fixed(&account.data()?).copied().ok_or_else(|| RegistryError::WrongAccount.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definition_pause_discriminator_is_the_anchor_one() {
        let hash = anchor_lang::sha256(b"account:DefinitionPauseV1");

        assert_eq!(hash.get(..8), Some(&DEFINITION_PAUSE_DISCRIMINATOR[..]));
    }
}
