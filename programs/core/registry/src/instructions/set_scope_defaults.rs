use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_spec::registry::scope::{
    ScopeDefaultsHeader, ScopeEntry, MAX_SCOPE_DEFAULT_ENTRIES, SCOPE_DEFAULTS_SEED, SCOPE_DEFAULTS_VERSION,
};
use intents_spec::wire::Reserved;

use crate::error::RegistryError;
use crate::scope_entry::{compile_entries, maximum_age, ScopeEntryArgs};
use crate::state::config::RegistryConfigV1;
use crate::state::scope::{set_entries, space, ScopeDefaultsAccount};
use crate::state::spec_header::SpecHeader;
use crate::state::{MaybeCreated, CONFIG_SEED};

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
    pub defaults: MaybeCreated<ScopeDefaultsAccount>,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct SetScopeDefaultsArgs {
    pub maximum_age: u32,
    pub entries: Vec<ScopeEntryArgs>,
}

impl SetScopeDefaultsArgs {
    /// `create_own_scope` can copy every entry.
    pub fn check_count(&self) -> Result<()> {
        require!(self.entries.len() <= MAX_SCOPE_DEFAULT_ENTRIES, RegistryError::TooManyScopeEntries);

        Ok(())
    }
}

pub fn set_scope_defaults(ctx: &mut Context<SetScopeDefaults>, args: SetScopeDefaultsArgs) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut entries = compile_entries(&args.entries, remaining)?;
    require!(entries.iter().all(ScopeEntry::allows), RegistryError::InvalidScope);
    let maximum_age = maximum_age(args.maximum_age)?;
    let seeds = [SCOPE_DEFAULTS_SEED, &[ctx.bumps.defaults]];
    let size = space::<SpecHeader<ScopeDefaultsHeader>>(entries.len())?;
    let SetScopeDefaults { admin, defaults, .. } = &mut ctx.accounts;
    let defaults = defaults.get_or_create(admin, size, &seeds, &crate::ID)?;

    **defaults = ScopeDefaultsHeader { version: SCOPE_DEFAULTS_VERSION, reserved: Reserved::ZERO, maximum_age }.into();

    set_entries(defaults, &mut entries, admin)
}
