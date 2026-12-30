//! The entries of a scope as the instructions name them, and their compiler. `create_scope`,
//! `update_scope` and `set_scope_defaults` share them.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::Zeroable;
use intents_spec::registry::scope::{EntryEffect, ScopeEntry, ScopeLimit, MAX_LIMITS};
use intents_spec::registry::scope_rule::{ScopeKind, ScopeRule};
use intents_spec::wire::{Checked, PodU32, Reserved};
use intents_spec::MessageAge;
use intents_spec::{Implementation, Interface};

use crate::error::RegistryError;
use crate::intent_args::AccountSlot;
use crate::state::version::{ImplementationVersion, InterfaceVersion};
use crate::state::{spec_address, ProgramHasher, ORGANIZATION_SEED};
use crate::verify::scope;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeEntryArgs {
    pub rule: String,
    pub limits: Vec<ScopeLimitArgs>,
    pub interface: Option<AccountSlot>,
    pub implementation: Option<AccountSlot>,
    /// The code of an `EntryEffect`. A restriction without limits is a deny.
    pub effect: u8,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeLimitArgs {
    pub input: [u8; 32],
    pub value: [u8; 32],
    pub operator: u8,
    /// The base type's code, then 1 for an array or 0.
    pub value_type: [u8; 2],
}

pub(crate) fn maximum_age(seconds: u32) -> Result<PodU32> {
    let age = MessageAge::try_from(seconds).map_err(|_| RegistryError::InvalidScope)?;

    Ok(PodU32::new(age.seconds()))
}

/// Reserves the list once. The program heap never frees, so each growth of a list keeps the old
/// buffer, and a growing list of 18 entries used the whole heap.
pub(crate) fn compile_entries(args: &[ScopeEntryArgs], remaining: &[AccountView]) -> Result<Vec<ScopeEntry>> {
    args.iter().try_fold(Vec::with_capacity(args.len()), |mut entries, arg| {
        entries.push(compile_entry(arg, remaining)?);

        Ok(entries)
    })
}

pub(crate) fn compile_entry(args: &ScopeEntryArgs, remaining: &[AccountView]) -> Result<ScopeEntry> {
    let rule = ScopeRule::parse(&args.rule).map_err(|_| RegistryError::InvalidScope)?;
    let organization = anchor_lang::sha256(rule.organization().as_bytes());
    let publisher = Address::find_program_address(&[ORGANIZATION_SEED, &organization], &crate::ID).0;
    let mut entry = ScopeEntry::zeroed();
    entry.key = rule.key::<ProgramHasher>(&spec_address(&publisher));

    let len = args.rule.len();
    entry.rule.get_mut(..len).ok_or(RegistryError::InvalidScope)?.copy_from_slice(args.rule.as_bytes());
    entry.rule_len = u8::try_from(len).map_err(|_| RegistryError::InvalidScope)?;
    entry.effect = Checked::new(EntryEffect::try_from(args.effect).map_err(|_| RegistryError::InvalidScope)?);

    require!(args.limits.len() <= MAX_LIMITS, RegistryError::InvalidScopeLimit);
    entry.limit_count = u8::try_from(args.limits.len()).map_err(|_| RegistryError::InvalidScopeLimit)?;
    entry.limits.iter_mut().zip(&args.limits).for_each(|(limit, input)| *limit = scope_limit(input));
    entry.limits.get_mut(..args.limits.len()).ok_or(RegistryError::InvalidScopeLimit)?.sort_unstable();

    validate_entry(&entry, rule.kind(), args, remaining)?;

    Ok(entry)
}

pub(crate) fn scope_limit(input: &ScopeLimitArgs) -> ScopeLimit {
    ScopeLimit {
        input: input.input,
        value: input.value,
        op: Checked::from_bytes([input.operator]),
        value_type: Checked::from_bytes(input.value_type),
        reserved: Reserved::ZERO,
    }
}

pub(crate) fn limits(entry: &ScopeEntry) -> Result<&[ScopeLimit]> {
    entry.limits().map_err(|_| RegistryError::InvalidScopeLimit.into())
}

fn validate_entry(entry: &ScopeEntry, kind: ScopeKind, args: &ScopeEntryArgs, remaining: &[AccountView]) -> Result<()> {
    let limits = limits(entry)?;
    if limits.is_empty() {
        require!(args.interface.is_none() && args.implementation.is_none(), RegistryError::InvalidScope);
        return Ok(());
    }

    let interface = args.interface.and_then(|slot| slot.of(remaining));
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
        ScopeKind::Organization => return Err(RegistryError::InvalidScopeLimit.into()),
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
    let view = args.implementation.and_then(|slot| slot.of(remaining));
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

    let exact = implementation.id();

    Ok(intents_spec::registry::scope_rule::implementation_key::<ProgramHasher>(
        &exact.publisher,
        &exact.name_hash,
        exact.version,
    ))
}
