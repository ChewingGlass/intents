use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::{bytes_of, cast_slice};
use intents_spec::registry::scope::{
    ScopeDefaultsHeader, SCOPE_DEFAULTS_DISCRIMINATOR, SCOPE_DEFAULTS_HEADER_LEN, SCOPE_DEFAULTS_SEED,
    SCOPE_DEFAULTS_VERSION, SCOPE_ENTRY_LEN,
};
use intents_spec::wire::{PodU16, Reserved};

use crate::error::RegistryError;
use crate::instructions::change_scope::{compile_entries, entry_count, maximum_age, ScopeEntryArgs};
use crate::state::config::RegistryConfigV1;
use crate::state::{owned_data, CONFIG_SEED};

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
    let mut entries = compile_entries(&args.entries, &remaining)?;
    let header = ScopeDefaultsHeader {
        version: SCOPE_DEFAULTS_VERSION,
        reserved: Reserved::ZERO,
        maximum_age: maximum_age(args.maximum_age)?,
        entries: PodU16::new(entry_count(&mut entries)?),
    };
    let size = defaults_len(entries.len())?;
    let mut view = *ctx.accounts.defaults.account();

    if view.data_len() == 0 && view.owned_by(&Address::default()) {
        let seeds = [SCOPE_DEFAULTS_SEED, &[ctx.bumps.defaults]];
        anchor_lang::create_account_signed(ctx.accounts.admin.account(), &view, size, &crate::ID, &seeds)?;
    } else {
        owned_data(&view, &SCOPE_DEFAULTS_DISCRIMINATOR)?;
        if size != view.data_len() {
            let growing = size > view.data_len();
            anchor_lang::realloc_account(&mut view, size, ctx.accounts.admin.account(), growing)?;
        }
    }

    let mut data = view.try_borrow_mut()?;
    let (fixed, entries_data) =
        data.split_at_mut_checked(SCOPE_DEFAULTS_HEADER_LEN).ok_or(RegistryError::InvalidScope)?;
    let (discriminator, fixed) = fixed.split_at_mut(8);
    discriminator.copy_from_slice(&SCOPE_DEFAULTS_DISCRIMINATOR);
    fixed.copy_from_slice(bytes_of(&header));
    entries_data.copy_from_slice(cast_slice(&entries));

    Ok(())
}

fn defaults_len(entries: usize) -> Result<usize> {
    entries
        .checked_mul(SCOPE_ENTRY_LEN)
        .and_then(|bytes| bytes.checked_add(SCOPE_DEFAULTS_HEADER_LEN))
        .ok_or(RegistryError::InvalidScope.into())
}
