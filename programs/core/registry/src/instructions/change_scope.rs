use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::{bytes_of, Zeroable};
use intents_spec::registry::scope::{
    Enforcement, GuardTarget, ScopeEntry, ScopeGuardsV2, ScopeHeader, ScopeLimit, ScopeLock, MAX_LIMITS, SCOPE_SEED,
    SCOPE_VERSION,
};
use intents_spec::registry::scope_rule::{ScopeKind, ScopeRule};
use intents_spec::wire::{Checked, PodU16, PodU32, Reserved};
use intents_spec::MessageAge;
use intents_spec::{Implementation, Interface};

use crate::error::RegistryError;
use crate::instructions::loosen_scope::{Gate, LoosenScope, Loosening};
use crate::state::scope::{self as stored, set_entries, sort_unique, ScopeAccount};
use crate::state::spec_header::SpecHeader;
use crate::state::version::{ImplementationVersion, InterfaceVersion};
use crate::state::{spec_address, ProgramHasher, ORGANIZATION_SEED};
use crate::verify::scope;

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

#[derive(Accounts)]
pub struct ChangeScope {
    #[account(mut)]
    pub scope: ScopeAccount,
    #[account(mut, address = scope.authority() @ RegistryError::WrongAuthority)]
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
    require!(args.authority != Address::default(), RegistryError::WrongAuthority);
    let remaining = ctx.remaining_accounts();
    let mut entries = compile_entries(&args.entries, remaining)?;
    let creator = &ctx.accounts.creator;
    let scope = &mut ctx.accounts.scope;

    **scope = ScopeHeader {
        version: SCOPE_VERSION,
        lock: Checked::new(lock),
        loosen_delay_hours: PodU16::new(0),
        creator: spec_address(creator.address()),
        index: PodU16::new(args.index),
        authority: spec_address(&args.authority),
        maximum_age: maximum_age(args.maximum_age)?,
        enforcement: Checked::new(Enforcement::Enforced),
        reserved: Reserved::ZERO,
        follows: Default::default(),
        guards: ScopeGuardsV2::NONE,
    }
    .into();

    set_entries(scope, &mut entries, creator)
}

pub fn scope_widen(ctx: &mut Context<LoosenScope>, args: Vec<ScopeEntryArgs>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let added = compile_entries(&args, remaining)?;
    require!(ctx.accounts.scope.current_lock()? == ScopeLock::Editable, RegistryError::ScopeLocked);
    let mut entries = [ctx.accounts.scope.as_slice(), &added].concat();
    sort_unique(&mut entries)?;

    let gate = ctx.accounts.gate(&Loosening::Widen(&added), ctx.bumps.pending)?;
    if gate == Gate::Wait {
        return Ok(());
    }

    let accounts = &mut ctx.accounts;
    accounts.scope.change();
    set_entries(&mut accounts.scope, &mut entries, &accounts.authority)?;

    accounts.finish(gate)
}

pub fn scope_narrow(ctx: &mut Context<ChangeScope>, args: NarrowScopeArgs) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let scope = &mut ctx.accounts.scope;
    require!(scope.current_lock()? != ScopeLock::Frozen, RegistryError::ScopeLocked);
    let mut entries = scope.as_slice().to_vec();
    let mut replacements = Vec::with_capacity(args.replace.len());

    for change in args.replace {
        let old = remove_entry(&mut entries, &change.entry_hash)?;
        let new = compile_entry(&change.new_entry, remaining)?;
        require!(old.key == new.key && scope::tightens(limits(&old)?, limits(&new)?)?, RegistryError::ScopeLocked);
        replacements.push(new);
    }

    for hash in args.remove {
        remove_entry(&mut entries, &hash)?;
    }

    entries.append(&mut replacements);
    scope.change();

    set_entries(scope, &mut entries, &ctx.accounts.authority)
}

fn remove_entry(entries: &mut Vec<ScopeEntry>, hash: &[u8; 32]) -> Result<ScopeEntry> {
    let index = entries.iter().position(|entry| &anchor_lang::sha256(bytes_of(entry)) == hash);

    Ok(entries.swap_remove(index.ok_or(RegistryError::InvalidScope)?))
}

pub fn scope_set_maximum_age(ctx: &mut Context<LoosenScope>, seconds: u32) -> Result<()> {
    let age = maximum_age(seconds)?;
    let longer = seconds > ctx.accounts.scope.maximum_age.get();
    require!(may_change(ctx.accounts.scope.current_lock()?, longer), RegistryError::ScopeLocked);

    let gate = match longer {
        true => ctx.accounts.gate(&Loosening::MaximumAge(seconds), ctx.bumps.pending)?,
        false => Gate::Apply,
    };
    if gate == Gate::Wait {
        return Ok(());
    }

    ctx.accounts.scope.change().maximum_age = age;

    ctx.accounts.finish(gate)
}

/// Whether `lock` permits a change that loosens the scope, or one that tightens it.
pub(super) fn may_change(lock: ScopeLock, loosens: bool) -> bool {
    match lock {
        ScopeLock::Editable => true,
        ScopeLock::NarrowOnly => !loosens,
        ScopeLock::Frozen => false,
    }
}

/// A new guard is a tightening, so it applies at once, also under `NarrowOnly`.
pub fn scope_add_guard(ctx: &mut Context<ChangeScope>, guard: ScopeGuardArgs) -> Result<()> {
    require!(guard.program != crate::ID, RegistryError::InvalidScope);
    let scope = &mut ctx.accounts.scope;
    require!(scope.current_lock()? != ScopeLock::Frozen, RegistryError::ScopeLocked);
    let target = GuardTarget { program: spec_address(&guard.program), config: spec_address(&guard.config) };
    let guards = scope.guards.with_added(target).map_err(|_| RegistryError::InvalidScope)?;
    scope.change().guards = guards;

    Ok(())
}

pub fn scope_remove_guard(ctx: &mut Context<LoosenScope>, program: Address) -> Result<()> {
    require!(ctx.accounts.scope.current_lock()? == ScopeLock::Editable, RegistryError::ScopeLocked);
    let guards = ctx.accounts.scope.guards.without(&spec_address(&program)).map_err(|_| RegistryError::InvalidScope)?;

    let gate = ctx.accounts.gate(&Loosening::RemoveGuard(&program), ctx.bumps.pending)?;
    if gate == Gate::Wait {
        return Ok(());
    }

    ctx.accounts.scope.change().guards = guards;

    ctx.accounts.finish(gate)
}

/// A followed scope replaces every setting of this one, so a change of it always loosens. The first
/// remaining account is the followed scope, which must itself follow no scope.
pub fn scope_set_follows(ctx: &mut Context<LoosenScope>, follows: Option<Address>) -> Result<()> {
    require!(ctx.accounts.scope.current_lock()? == ScopeLock::Editable, RegistryError::ScopeLocked);
    if let Some(target) = &follows {
        require!(target != ctx.accounts.scope.address(), RegistryError::InvalidScope);
        let remaining = ctx.remaining_accounts();
        let account = remaining.first().filter(|account| account.address() == target);
        let followed = ScopeAccount::load(*account.ok_or(RegistryError::InvalidScope)?)?;
        require!(followed.follows().is_none(), RegistryError::InvalidScope);
    }

    let gate = ctx.accounts.gate(&Loosening::Follows(follows.as_ref()), ctx.bumps.pending)?;
    if gate == Gate::Wait {
        return Ok(());
    }

    ctx.accounts.scope.change().follows = follows.as_ref().map(spec_address).unwrap_or_default();

    ctx.accounts.finish(gate)
}

pub fn scope_set_lock(ctx: &mut Context<ChangeScope>, lock: u8) -> Result<()> {
    let lock = ScopeLock::try_from(lock).map_err(|_| RegistryError::InvalidScope)?;
    let scope = &mut ctx.accounts.scope;
    let current = scope.current_lock()?;
    require!(current != ScopeLock::Frozen && lock.code() > current.code(), RegistryError::ScopeLocked);
    scope.change().lock = Checked::new(lock);

    Ok(())
}

/// A new authority could cancel the owner's pending changes, so the handover of an editable scope
/// waits like a loosening.
pub fn scope_set_authority(ctx: &mut Context<LoosenScope>, authority: Address) -> Result<()> {
    require!(authority != Address::default(), RegistryError::WrongAuthority);
    let editable = ctx.accounts.scope.lock == Checked::new(ScopeLock::Editable);
    let gate = match editable {
        true => ctx.accounts.gate(&Loosening::Authority(&authority), ctx.bumps.pending)?,
        false => Gate::Apply,
    };
    if gate == Gate::Wait {
        return Ok(());
    }

    ctx.accounts.scope.change().authority = spec_address(&authority);

    ctx.accounts.finish(gate)
}

pub(super) fn maximum_age(seconds: u32) -> Result<PodU32> {
    let age = MessageAge::try_from(seconds).map_err(|_| RegistryError::InvalidScope)?;

    Ok(PodU32::new(age.seconds()))
}

pub(super) fn compile_entries(args: &[ScopeEntryArgs], remaining: &[AccountView]) -> Result<Vec<ScopeEntry>> {
    args.iter().map(|arg| compile_entry(arg, remaining)).collect()
}

fn compile_entry(args: &ScopeEntryArgs, remaining: &[AccountView]) -> Result<ScopeEntry> {
    let rule = ScopeRule::parse(&args.rule).map_err(|_| RegistryError::InvalidScope)?;
    require!(rule.kind() != ScopeKind::Wrapper, RegistryError::InvalidScope);
    let organization = anchor_lang::sha256(rule.organization().as_bytes());
    let publisher = Address::find_program_address(&[ORGANIZATION_SEED, &organization], &crate::ID).0;
    let mut entry = ScopeEntry::zeroed();
    entry.key = rule.key::<ProgramHasher>(&spec_address(&publisher));

    let len = args.rule.len();
    entry.rule.get_mut(..len).ok_or(RegistryError::InvalidScope)?.copy_from_slice(args.rule.as_bytes());
    entry.rule_len = u8::try_from(len).map_err(|_| RegistryError::InvalidScope)?;

    require!(args.limits.len() <= MAX_LIMITS, RegistryError::InvalidScopeLimit);
    entry.limit_count = u8::try_from(args.limits.len()).map_err(|_| RegistryError::InvalidScopeLimit)?;
    entry.limits.iter_mut().zip(&args.limits).for_each(|(limit, input)| *limit = scope_limit(input));
    entry.limits.get_mut(..args.limits.len()).ok_or(RegistryError::InvalidScopeLimit)?.sort_unstable();

    validate_entry(&entry, rule.kind(), args, remaining)?;

    Ok(entry)
}

fn scope_limit(input: &ScopeLimitArgs) -> ScopeLimit {
    ScopeLimit {
        input: input.input,
        value: input.value,
        op: Checked::from_bytes([input.operator]),
        value_type: input.value_type,
        reserved: [0; 2],
    }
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
    let version = InterfaceVersion::load(*interface.ok_or(RegistryError::InvalidScopeLimit)?)?;
    let interface = Interface::parse_published(version.as_slice()).map_err(|_| RegistryError::InvalidScopeLimit)?;
    let key = match kind {
        ScopeKind::Interface => {
            require!(args.implementation.is_none(), RegistryError::InvalidScopeLimit);
            let id = interface.id();

            intents_spec::registry::scope_rule::interface_key::<ProgramHasher>(
                &id.publisher,
                &id.name_hash,
                id.version.major.get(),
            )
        }
        ScopeKind::Implementation => implementation_key(args, remaining, &interface)?,
        ScopeKind::Organization | ScopeKind::Wrapper => return Err(RegistryError::InvalidScopeLimit.into()),
    };
    require!(key == entry.key, RegistryError::InvalidScopeLimit);
    require!(
        limits.windows(2).all(|pair| matches!(pair, [left, right] if left != right)),
        RegistryError::InvalidScopeLimit
    );

    scope::validate_limits(&interface, limits)
}

/// The exact key of the implementation that `args` names, which must implement the major of
/// `interface`.
fn implementation_key(args: &ScopeEntryArgs, remaining: &[AccountView], interface: &Interface<'_>) -> Result<[u8; 32]> {
    let view = args.implementation.and_then(|index| remaining.get(usize::from(index)));
    let version = ImplementationVersion::load(*view.ok_or(RegistryError::InvalidScopeLimit)?)?;
    let implementation =
        Implementation::parse_published(version.as_slice()).map_err(|_| RegistryError::InvalidScopeLimit)?;
    let implements = implementation.implements();
    let id = interface.id();
    require!(
        implements.publisher == id.publisher
            && implements.name_hash == id.name_hash
            && implements.version.major == id.version.major,
        RegistryError::InvalidScopeLimit
    );

    let [_, _, exact, _] = intents_spec::registry::scope_rule::candidate_keys::<ProgramHasher>(implementation.id(), id);

    Ok(exact)
}
