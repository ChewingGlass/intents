use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_spec::registry::scope::{ScopeDefaultsHeader, SCOPE_DEFAULTS_SEED, SCOPE_DEFAULTS_VERSION};
use intents_spec::wire::Reserved;

use crate::error::RegistryError;
use crate::instructions::change_scope::{compile_entries, maximum_age, ScopeEntryArgs};
use crate::state::config::RegistryConfigV1;
use crate::state::scope::{set_entries, space, ScopeDefaultsAccount};
use crate::state::spec_header::SpecHeader;
use crate::state::{load_or_create, CONFIG_SEED};

/// The admin writes the scope defaults at the PDA of `"scope defaults"`. The config has a fixed size
/// and the entries do not, so the defaults are a separate account.
#[derive(Accounts)]
pub struct SetScopeDefaults {
    #[account(seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    #[account(mut, address = config.admin @ RegistryError::WrongAuthority)]
    pub admin: Signer,
    /// Created or resized here.
    #[account(mut, seeds = [SCOPE_DEFAULTS_SEED], bump)]
    pub defaults: UncheckedAccount,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct SetScopeDefaultsArgs {
    pub maximum_age: u32,
    pub entries: Vec<ScopeEntryArgs>,
}

pub fn set_scope_defaults(ctx: &mut Context<SetScopeDefaults>, args: SetScopeDefaultsArgs) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut entries = compile_entries(&args.entries, remaining)?;
    let maximum_age = maximum_age(args.maximum_age)?;
    let accounts = &ctx.accounts;
    let seeds = [SCOPE_DEFAULTS_SEED, &[ctx.bumps.defaults]];
    let size = space::<SpecHeader<ScopeDefaultsHeader>>(entries.len())?;
    let mut defaults: ScopeDefaultsAccount =
        load_or_create(accounts.defaults.account(), &accounts.admin, size, &seeds)?;

    *defaults = ScopeDefaultsHeader { version: SCOPE_DEFAULTS_VERSION, reserved: Reserved::ZERO, maximum_age }.into();

    set_entries(&mut defaults, &mut entries, &accounts.admin)
}
