use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::{bytes_of, cast_slice, Zeroable};
use sdp_intents_bunker_text::{MessageAge, ScopeKind, ScopeRule};
use sdp_intents_spec::scope::{
    Scope, ScopeEntry, ScopeHeader, ScopeLimit, ScopeLock, MAX_LIMITS, SCOPE_DISCRIMINATOR, SCOPE_ENTRY_LEN,
    SCOPE_HEADER_LEN, SCOPE_SEED, SCOPE_VERSION,
};
use sdp_intents_spec::wire::{DocumentKind, PodU16, PodU32};
use sdp_intents_spec::{Implementation, Interface};

use crate::error::RegistryError;
use crate::state::{owned_data, spec_address, version, ORGANIZATION_SEED};
use crate::verify::scope;

#[derive(Accounts)]
#[instruction(_args: CreateScopeArgs)]
pub struct CreateScope {
    #[account(mut)]
    pub creator: Signer,
    #[account(mut, seeds = [SCOPE_SEED, creator.address().as_ref(), &_args.index.to_le_bytes()], bump)]
    pub scope: UncheckedAccount,
    pub system_program: Program<System>,
}

#[derive(Accounts)]
pub struct ChangeScope {
    #[account(mut, constraint = scope_authority(&scope)? == *authority.address() @ RegistryError::WrongAuthority)]
    pub scope: UncheckedAccount,
    #[account(mut)]
    pub authority: Signer,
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

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeEntryArgs {
    pub rule: String,
    pub limits: Vec<ScopeLimitArgs>,
    pub interface: Option<u8>,
    pub implementation: Option<u8>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeLimitArgs {
    pub input: [u8; 32],
    pub value: [u8; 32],
    pub operator: u8,
    pub value_type: u8,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct NarrowScopeArgs {
    pub remove: Vec<[u8; 32]>,
    pub replace: Vec<ScopeReplacement>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeReplacement {
    pub entry_hash: [u8; 32],
    pub new_entry: ScopeEntryArgs,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeGuardArgs {
    pub program: Address,
    pub config: Address,
}

pub fn scope_create(ctx: &mut Context<CreateScope>, args: CreateScopeArgs) -> Result<()> {
    let lock = ScopeLock::try_from(args.lock).map_err(|_| RegistryError::InvalidScope)?;
    // The zero address has no key, so a frozen scope with this authority can never change.
    require!(args.authority != Address::default() || lock == ScopeLock::Frozen, RegistryError::WrongAuthority);
    let remaining = ctx.remaining_accounts();
    let mut entries = compile_entries(&args.entries, &remaining)?;
    let creator = ctx.accounts.creator.account();
    let header = ScopeHeader {
        version: SCOPE_VERSION,
        lock: u8::from(lock),
        reserved: [0; 2],
        creator: spec_address(creator.address()),
        index: PodU16::new(args.index),
        authority: spec_address(&args.authority),
        maximum_age: maximum_age(args.maximum_age)?,
        guard_program: Default::default(),
        guard_config: Default::default(),
        entries: PodU16::new(entry_count(&mut entries)?),
    };

    let mut view = *ctx.accounts.scope.account();
    let seeds = [SCOPE_SEED, creator.address().as_ref(), &args.index.to_le_bytes(), &[ctx.bumps.scope]];
    anchor_lang::create_account_signed(creator, &view, scope_len(entries.len())?, &crate::ID, &seeds)?;

    write_scope(&mut view, &header, &entries)
}

pub fn scope_widen(ctx: &mut Context<ChangeScope>, args: Vec<ScopeEntryArgs>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut added = compile_entries(&args, &remaining)?;
    let mut edit = ScopeEdit::load(&ctx.accounts)?;
    require!(edit.lock()? == ScopeLock::Editable, RegistryError::ScopeLocked);
    edit.entries.append(&mut added);

    edit.save(&ctx.accounts)
}

pub fn scope_narrow(ctx: &mut Context<ChangeScope>, args: NarrowScopeArgs) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts)?;
    require!(edit.lock()? != ScopeLock::Frozen, RegistryError::ScopeLocked);
    let remaining = ctx.remaining_accounts();
    let mut replacements = Vec::with_capacity(args.replace.len());

    for change in args.replace {
        let old = edit.remove(&change.entry_hash)?;
        let new = compile_entry(&change.new_entry, &remaining)?;
        require!(old.key == new.key && scope::tightens(limits(&old)?, limits(&new)?)?, RegistryError::ScopeLocked);
        replacements.push(new);
    }

    for hash in args.remove {
        edit.remove(&hash)?;
    }

    edit.entries.append(&mut replacements);

    edit.save(&ctx.accounts)
}

pub fn scope_set_maximum_age(ctx: &mut Context<ChangeScope>, seconds: u32) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts)?;
    match edit.lock()? {
        ScopeLock::Editable => (),
        ScopeLock::NarrowOnly => require!(seconds <= edit.header.maximum_age.get(), RegistryError::ScopeLocked),
        ScopeLock::Frozen => return Err(RegistryError::ScopeLocked.into()),
    }

    edit.header.maximum_age = maximum_age(seconds)?;

    edit.save(&ctx.accounts)
}

pub fn scope_set_guard(ctx: &mut Context<ChangeScope>, guard: Option<ScopeGuardArgs>) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts)?;
    let original = edit.header.guard().map_err(|_| RegistryError::InvalidScope)?;
    match edit.lock()? {
        ScopeLock::Editable => (),
        ScopeLock::NarrowOnly => require!(original.is_none() && guard.is_some(), RegistryError::ScopeLocked),
        ScopeLock::Frozen => return Err(RegistryError::ScopeLocked.into()),
    }

    if let Some(guard) = guard {
        require!(guard.program != crate::ID, RegistryError::InvalidScope);
        require!(
            guard.program != Address::default() && guard.config != Address::default(),
            RegistryError::InvalidScope
        );
        edit.header.guard_program = spec_address(&guard.program);
        edit.header.guard_config = spec_address(&guard.config);
    } else {
        edit.header.guard_program = Default::default();
        edit.header.guard_config = Default::default();
    }

    edit.save(&ctx.accounts)
}

pub fn scope_set_lock(ctx: &mut Context<ChangeScope>, lock: u8) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts)?;
    ScopeLock::try_from(lock).map_err(|_| RegistryError::InvalidScope)?;
    require!(edit.lock()? != ScopeLock::Frozen && lock > edit.header.lock, RegistryError::ScopeLocked);
    edit.header.lock = lock;

    edit.save(&ctx.accounts)
}

pub fn scope_set_authority(ctx: &mut Context<ChangeScope>, authority: Address) -> Result<()> {
    require!(authority != Address::default(), RegistryError::WrongAuthority);
    let mut edit = ScopeEdit::load(&ctx.accounts)?;
    edit.header.authority = spec_address(&authority);

    edit.save(&ctx.accounts)
}

fn scope_authority(account: &UncheckedAccount) -> Result<Address> {
    let data = owned_data(account.account(), &SCOPE_DISCRIMINATOR)?;
    let scope = Scope::parse(&data).map_err(|_| RegistryError::InvalidScope)?;

    Ok(Address::new_from_array(scope.header.authority.0))
}

struct ScopeEdit {
    header: ScopeHeader,
    entries: Vec<ScopeEntry>,
}

impl ScopeEdit {
    fn load(accounts: &ChangeScope) -> Result<Self> {
        let data = owned_data(accounts.scope.account(), &SCOPE_DISCRIMINATOR)?;
        let scope = Scope::parse(&data).map_err(|_| RegistryError::InvalidScope)?;

        Ok(Self { header: *scope.header, entries: scope.entries.to_vec() })
    }

    fn lock(&self) -> Result<ScopeLock> {
        self.header.lock().map_err(|_| RegistryError::InvalidScope.into())
    }

    fn remove(&mut self, hash: &[u8; 32]) -> Result<ScopeEntry> {
        let index = self.entries.iter().position(|entry| &anchor_lang::sha256(bytes_of(entry)) == hash);

        Ok(self.entries.swap_remove(index.ok_or(RegistryError::InvalidScope)?))
    }

    fn save(mut self, accounts: &ChangeScope) -> Result<()> {
        self.header.entries = PodU16::new(entry_count(&mut self.entries)?);
        let mut view = *accounts.scope.account();
        let size = scope_len(self.entries.len())?;
        if size != view.data_len() {
            let growing = size > view.data_len();
            anchor_lang::realloc_account(&mut view, size, accounts.authority.account(), growing)?;
        }

        write_scope(&mut view, &self.header, &self.entries)
    }
}

fn write_scope(view: &mut AccountView, header: &ScopeHeader, entries: &[ScopeEntry]) -> Result<()> {
    let mut data = view.try_borrow_mut()?;
    let (fixed, entries_data) = data.split_at_mut_checked(SCOPE_HEADER_LEN).ok_or(RegistryError::InvalidScope)?;
    let (discriminator, fixed) = fixed.split_at_mut(8);
    discriminator.copy_from_slice(&SCOPE_DISCRIMINATOR);
    fixed.copy_from_slice(bytes_of(header));
    entries_data.copy_from_slice(cast_slice(entries));

    Ok(())
}

fn maximum_age(seconds: u32) -> Result<PodU32> {
    let age = MessageAge::try_from(seconds).map_err(|_| RegistryError::InvalidScope)?;

    Ok(PodU32::new(age.seconds()))
}

fn scope_len(entries: usize) -> Result<usize> {
    entries
        .checked_mul(SCOPE_ENTRY_LEN)
        .and_then(|bytes| bytes.checked_add(SCOPE_HEADER_LEN))
        .ok_or(RegistryError::InvalidScope.into())
}

fn entry_count(entries: &mut [ScopeEntry]) -> Result<u16> {
    entries.sort_unstable_by(ScopeEntry::compare);
    let unique = entries.windows(2).all(|pair| matches!(pair, [left, right] if left.compare(right).is_lt()));
    require!(unique, RegistryError::InvalidScope);

    u16::try_from(entries.len()).map_err(|_| RegistryError::InvalidScope.into())
}

fn compile_entries(args: &[ScopeEntryArgs], remaining: &[AccountView]) -> Result<Vec<ScopeEntry>> {
    args.iter().map(|arg| compile_entry(arg, remaining)).collect()
}

fn compile_entry(args: &ScopeEntryArgs, remaining: &[AccountView]) -> Result<ScopeEntry> {
    let rule = ScopeRule::parse(&args.rule).map_err(|_| RegistryError::InvalidScope)?;
    require!(rule.kind() != ScopeKind::Wrapper, RegistryError::InvalidScope);
    let organization = anchor_lang::sha256(rule.organization().as_bytes());
    let publisher = Address::find_program_address(&[ORGANIZATION_SEED, &organization], &crate::ID).0;
    let key = rule.key(&spec_address(&publisher));
    let mut entry = ScopeEntry::zeroed();
    let len = args.rule.len();
    entry.rule.get_mut(..len).ok_or(RegistryError::InvalidScope)?.copy_from_slice(args.rule.as_bytes());
    entry.rule_len = u8::try_from(len).map_err(|_| RegistryError::InvalidScope)?;
    entry.key = key;
    require!(args.limits.len() <= MAX_LIMITS, RegistryError::InvalidScopeLimit);
    entry.limit_count = u8::try_from(args.limits.len()).map_err(|_| RegistryError::InvalidScopeLimit)?;
    for (limit, input) in entry.limits.iter_mut().zip(&args.limits) {
        *limit = ScopeLimit {
            input: input.input,
            value: input.value,
            op: input.operator,
            value_type: input.value_type,
            reserved: [0; 2],
        };
    }

    entry.limits.get_mut(..args.limits.len()).ok_or(RegistryError::InvalidScopeLimit)?.sort_unstable();
    validate_entry(&entry, rule.kind(), args, remaining)?;

    Ok(entry)
}

fn limits(entry: &ScopeEntry) -> Result<&[ScopeLimit]> {
    entry.limits().map_err(|_| RegistryError::InvalidScopeLimit.into())
}

fn validate_entry(entry: &ScopeEntry, kind: ScopeKind, args: &ScopeEntryArgs, remaining: &[AccountView]) -> Result<()> {
    let limits = limits(entry)?;
    if limits.is_empty() {
        require!(args.interface.is_none() && args.implementation.is_none(), RegistryError::InvalidScope);
        return Ok(());
    }

    let interface = args.interface.and_then(|index| remaining.get(usize::from(index)));
    let data = version::load(interface.ok_or(RegistryError::InvalidScopeLimit)?, DocumentKind::Interface)?;
    let interface =
        Interface::parse_published(version::document(&data)?).map_err(|_| RegistryError::InvalidScopeLimit)?;
    let key = match kind {
        ScopeKind::Interface => {
            require!(args.implementation.is_none(), RegistryError::InvalidScopeLimit);
            let id = interface.id();

            sdp_intents_bunker_text::interface_key(&id.publisher, &id.name_hash, id.version.major.get())
        }
        ScopeKind::Implementation => {
            let view = args.implementation.and_then(|index| remaining.get(usize::from(index)));
            let data = version::load(view.ok_or(RegistryError::InvalidScopeLimit)?, DocumentKind::Implementation)?;
            let implementation = Implementation::parse_published(version::document(&data)?)
                .map_err(|_| RegistryError::InvalidScopeLimit)?;
            let implements = implementation.implements();
            let id = interface.id();
            require!(
                implements.publisher == id.publisher
                    && implements.name_hash == id.name_hash
                    && implements.version.major == id.version.major,
                RegistryError::InvalidScopeLimit
            );

            let [_, _, exact, _] = sdp_intents_bunker_text::candidate_keys(implementation.id(), id);
            exact
        }
        ScopeKind::Organization | ScopeKind::Wrapper => return Err(RegistryError::InvalidScopeLimit.into()),
    };
    require!(key == entry.key, RegistryError::InvalidScopeLimit);
    require!(
        limits.windows(2).all(|pair| matches!(pair, [left, right] if left != right)),
        RegistryError::InvalidScopeLimit
    );

    scope::validate_limits(&interface, limits)
}
