use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::{bytes_of, cast_slice, Zeroable};
use intents_spec::registry::scope::{
    Enforcement, GuardTarget, Scope, ScopeEntry, ScopeGuardsV2, ScopeHeader, ScopeLimit, ScopeLock, MAX_LIMITS,
    SCOPE_DISCRIMINATOR, SCOPE_ENTRY_LEN, SCOPE_HEADER_LEN, SCOPE_SEED, SCOPE_VERSION,
};
use intents_spec::registry::scope_rule::{ScopeKind, ScopeRule};
use intents_spec::wire::{Checked, DocumentKind, PodU16, PodU32, Reserved};
use intents_spec::MessageAge;
use intents_spec::{Implementation, Interface};

use crate::error::RegistryError;
use crate::instructions::loosen_scope::{Gate, LoosenScope, Loosening};
use crate::state::scope::ScopeAccount;
use crate::state::{spec_address, version, ProgramHasher, ORGANIZATION_SEED};
use crate::verify::scope;

#[derive(Accounts)]
#[instruction(_args: CreateScopeArgs)]
pub struct CreateScope {
    #[account(mut)]
    pub creator: Signer,
    /// Created here. Its size follows the entries.
    #[account(mut, seeds = [SCOPE_SEED, creator.address().as_ref(), &_args.index.to_le_bytes()], bump)]
    pub scope: UncheckedAccount,
    pub system_program: Program<System>,
}

#[derive(Accounts)]
pub struct ChangeScope {
    #[account(mut)]
    pub scope: ScopeAccount,
    #[account(mut, address = scope.authority()? @ RegistryError::WrongAuthority)]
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
    let mut entries = compile_entries(&args.entries, &remaining)?;
    let creator = ctx.accounts.creator.account();
    let header = ScopeHeader {
        version: SCOPE_VERSION,
        lock: Checked::new(lock),
        loosen_delay_hours: PodU16::new(0),
        creator: spec_address(creator.address()),
        index: PodU16::new(args.index),
        authority: spec_address(&args.authority),
        maximum_age: maximum_age(args.maximum_age)?,
        entries: PodU16::new(entry_count(&mut entries)?),
        enforcement: Checked::new(Enforcement::Enforced),
        reserved: Reserved::ZERO,
        follows: Default::default(),
        guards: ScopeGuardsV2::NONE,
    };

    let mut view = *ctx.accounts.scope.account();
    let seeds = [SCOPE_SEED, creator.address().as_ref(), &args.index.to_le_bytes(), &[ctx.bumps.scope]];
    anchor_lang::create_account_signed(creator, &view, scope_len(entries.len())?, &crate::ID, &seeds)?;

    write_scope(&mut view, &header, &entries)
}

pub fn scope_widen(ctx: &mut Context<LoosenScope>, args: Vec<ScopeEntryArgs>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let added = compile_entries(&args, &remaining)?;
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
    require!(edit.lock()? == ScopeLock::Editable, RegistryError::ScopeLocked);
    edit.entries.extend_from_slice(&added);
    entry_count(&mut edit.entries)?;

    let delay = edit.header.loosen_delay_hours.get();
    let gate = ctx.accounts.gate(delay, &Loosening::Widen(&added), ctx.bumps.pending)?;
    if gate == Gate::Wait {
        return Ok(());
    }

    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)?;

    ctx.accounts.finish(gate)
}

pub fn scope_narrow(ctx: &mut Context<ChangeScope>, args: NarrowScopeArgs) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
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

    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)
}

pub fn scope_set_maximum_age(ctx: &mut Context<LoosenScope>, seconds: u32) -> Result<()> {
    let age = maximum_age(seconds)?;
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
    let longer = seconds > edit.header.maximum_age.get();
    match edit.lock()? {
        ScopeLock::Editable => (),
        ScopeLock::NarrowOnly => require!(!longer, RegistryError::ScopeLocked),
        ScopeLock::Frozen => return Err(RegistryError::ScopeLocked.into()),
    }

    let delay = edit.header.loosen_delay_hours.get();
    let gate = match longer {
        true => ctx.accounts.gate(delay, &Loosening::MaximumAge(seconds), ctx.bumps.pending)?,
        false => Gate::Apply,
    };
    if gate == Gate::Wait {
        return Ok(());
    }

    edit.header.maximum_age = age;
    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)?;

    ctx.accounts.finish(gate)
}

/// A new guard is a tightening, so it applies at once, also under `NarrowOnly`.
pub fn scope_add_guard(ctx: &mut Context<ChangeScope>, guard: ScopeGuardArgs) -> Result<()> {
    require!(guard.program != crate::ID, RegistryError::InvalidScope);
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
    require!(edit.lock()? != ScopeLock::Frozen, RegistryError::ScopeLocked);
    let target = GuardTarget { program: spec_address(&guard.program), config: spec_address(&guard.config) };
    edit.header.guards = edit.header.guards.with_added(target).map_err(|_| RegistryError::InvalidScope)?;

    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)
}

pub fn scope_remove_guard(ctx: &mut Context<LoosenScope>, program: Address) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
    require!(edit.lock()? == ScopeLock::Editable, RegistryError::ScopeLocked);
    let guards = edit.header.guards.without(&spec_address(&program)).map_err(|_| RegistryError::InvalidScope)?;

    let delay = edit.header.loosen_delay_hours.get();
    let gate = ctx.accounts.gate(delay, &Loosening::RemoveGuard(&program), ctx.bumps.pending)?;
    if gate == Gate::Wait {
        return Ok(());
    }

    edit.header.guards = guards;
    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)?;

    ctx.accounts.finish(gate)
}

/// A followed scope replaces every setting of this one, so a change of it always loosens. The first
/// remaining account is the followed scope, which must itself follow no scope.
pub fn scope_set_follows(ctx: &mut Context<LoosenScope>, follows: Option<Address>) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
    require!(edit.lock()? == ScopeLock::Editable, RegistryError::ScopeLocked);
    if let Some(target) = &follows {
        require!(target != ctx.accounts.scope.address(), RegistryError::InvalidScope);
        let remaining = ctx.remaining_accounts();
        let account = remaining.first().filter(|account| account.address() == target && account.owned_by(&crate::ID));
        let data = account.ok_or(RegistryError::InvalidScope)?.try_borrow()?;
        let followed = Scope::parse(&data).map_err(|_| RegistryError::InvalidScope)?;
        require!(followed.header.follows().is_none(), RegistryError::InvalidScope);
    }

    let delay = edit.header.loosen_delay_hours.get();
    let gate = ctx.accounts.gate(delay, &Loosening::Follows(follows.as_ref()), ctx.bumps.pending)?;
    if gate == Gate::Wait {
        return Ok(());
    }

    edit.header.follows = follows.as_ref().map(spec_address).unwrap_or_default();
    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)?;

    ctx.accounts.finish(gate)
}

pub fn scope_set_lock(ctx: &mut Context<ChangeScope>, lock: u8) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
    let lock = ScopeLock::try_from(lock).map_err(|_| RegistryError::InvalidScope)?;
    let current = edit.lock()?;
    require!(current != ScopeLock::Frozen && lock.code() > current.code(), RegistryError::ScopeLocked);
    edit.header.lock = Checked::new(lock);

    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)
}

/// A new authority could cancel the owner's pending changes, so the handover waits like a loosening.
pub fn scope_set_authority(ctx: &mut Context<LoosenScope>, authority: Address) -> Result<()> {
    require!(authority != Address::default(), RegistryError::WrongAuthority);
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
    let delay = match edit.lock()? {
        ScopeLock::Editable => edit.header.loosen_delay_hours.get(),
        ScopeLock::NarrowOnly | ScopeLock::Frozen => 0,
    };
    let gate = ctx.accounts.gate(delay, &Loosening::Authority(&authority), ctx.bumps.pending)?;
    if gate == Gate::Wait {
        return Ok(());
    }

    edit.header.authority = spec_address(&authority);
    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)?;

    ctx.accounts.finish(gate)
}

pub(crate) struct ScopeEdit {
    pub header: ScopeHeader,
    entries: Vec<ScopeEntry>,
}

impl ScopeEdit {
    pub fn load(scope: &ScopeAccount) -> Result<Self> {
        let data = scope.data()?;
        let scope = Scope::parse(&data).map_err(|_| RegistryError::InvalidScope)?;

        Ok(Self { header: *scope.header, entries: scope.entries.to_vec() })
    }

    pub fn lock(&self) -> Result<ScopeLock> {
        self.header.lock().map_err(|_| RegistryError::InvalidScope.into())
    }

    fn remove(&mut self, hash: &[u8; 32]) -> Result<ScopeEntry> {
        let index = self.entries.iter().position(|entry| &anchor_lang::sha256(bytes_of(entry)) == hash);

        Ok(self.entries.swap_remove(index.ok_or(RegistryError::InvalidScope)?))
    }

    /// Writes the change to `scope`. `payer` pays for a larger account and takes the rent of a smaller one.
    /// The authority signs every change, so the scope binds from now on.
    pub fn save(mut self, scope: &ScopeAccount, payer: &Signer) -> Result<()> {
        self.header.entries = PodU16::new(entry_count(&mut self.entries)?);
        self.header.enforcement = Checked::new(Enforcement::Enforced);
        let mut view = *scope.account();
        let size = scope_len(self.entries.len())?;
        if size != view.data_len() {
            let growing = size > view.data_len();
            anchor_lang::realloc_account(&mut view, size, payer.account(), growing)?;
        }

        write_scope(&mut view, &self.header, &self.entries)
    }
}

pub(super) fn write_scope(view: &mut AccountView, header: &ScopeHeader, entries: &[ScopeEntry]) -> Result<()> {
    let mut data = view.try_borrow_mut()?;
    let (fixed, entries_data) = data.split_at_mut_checked(SCOPE_HEADER_LEN).ok_or(RegistryError::InvalidScope)?;
    let (discriminator, fixed) = fixed.split_at_mut(8);
    discriminator.copy_from_slice(&SCOPE_DISCRIMINATOR);
    fixed.copy_from_slice(bytes_of(header));
    entries_data.copy_from_slice(cast_slice(entries));

    Ok(())
}

pub(super) fn maximum_age(seconds: u32) -> Result<PodU32> {
    let age = MessageAge::try_from(seconds).map_err(|_| RegistryError::InvalidScope)?;

    Ok(PodU32::new(age.seconds()))
}

pub(super) fn scope_len(entries: usize) -> Result<usize> {
    entries
        .checked_mul(SCOPE_ENTRY_LEN)
        .and_then(|bytes| bytes.checked_add(SCOPE_HEADER_LEN))
        .ok_or(RegistryError::InvalidScope.into())
}

pub(super) fn entry_count(entries: &mut [ScopeEntry]) -> Result<u16> {
    entries.sort_unstable_by(ScopeEntry::compare);
    let unique = entries.windows(2).all(|pair| matches!(pair, [left, right] if left.compare(right).is_lt()));
    require!(unique, RegistryError::InvalidScope);

    u16::try_from(entries.len()).map_err(|_| RegistryError::InvalidScope.into())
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
    let data = version::load(interface.ok_or(RegistryError::InvalidScopeLimit)?, DocumentKind::Interface)?;
    let interface =
        Interface::parse_published(version::document(&data)?).map_err(|_| RegistryError::InvalidScopeLimit)?;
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
    let data = version::load(view.ok_or(RegistryError::InvalidScopeLimit)?, DocumentKind::Implementation)?;
    let implementation =
        Implementation::parse_published(version::document(&data)?).map_err(|_| RegistryError::InvalidScopeLimit)?;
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
