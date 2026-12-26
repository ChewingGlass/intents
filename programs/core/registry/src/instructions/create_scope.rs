use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_spec::registry::scope::{Enforcement, ScopeHeader, ScopeLock, SCOPE_SEED};

use crate::error::RegistryError;
use crate::scope_entry::{compile_entries, maximum_age, ScopeEntryArgs};
use crate::state::scope::{self as stored, new_scope, set_entries, ScopeAccount, ScopePlace};
use crate::state::spec_address;
use crate::state::spec_header::SpecHeader;

#[derive(Accounts)]
#[instruction(_args: CreateScopeArgs)]
pub struct CreateScope {
    #[account(mut)]
    pub creator: Signer,
    #[account(
        init,
        payer = creator,
        space = stored::space::<SpecHeader<ScopeHeader>>(_args.entries.len())?,
        seeds = [SCOPE_SEED, creator.address().as_ref(), &_args.index.to_le_bytes()],
        bump
    )]
    pub scope: ScopeAccount,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct CreateScopeArgs {
    pub index: u16,
    pub authority: Address,
    pub lock: u8,
    pub maximum_age: u32,
    pub entries: Vec<ScopeEntryArgs>,
}

impl CreateScopeArgs {
    pub fn check(&self) -> Result<()> {
        self.lock()?;
        require!(self.authority != Address::default(), RegistryError::WrongAuthority);

        Ok(())
    }

    fn lock(&self) -> Result<ScopeLock> {
        ScopeLock::try_from(self.lock).map_err(|_| RegistryError::InvalidScope.into())
    }
}

pub fn scope_create(ctx: &mut Context<CreateScope>, args: CreateScopeArgs) -> Result<()> {
    let lock = args.lock()?;
    let remaining = ctx.remaining_accounts();
    let mut entries = compile_entries(&args.entries, remaining)?;
    let creator = &ctx.accounts.creator;
    let scope = &mut ctx.accounts.scope;

    let place = ScopePlace::Indexed { creator: spec_address(creator.address()), index: args.index };
    let maximum_age = maximum_age(args.maximum_age)?;
    let header = new_scope(place, spec_address(&args.authority), lock, maximum_age, Enforcement::Enforced);
    **scope = header.into();

    set_entries(scope, &mut entries, creator)
}
