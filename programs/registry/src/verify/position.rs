//! Where the instructions are that `begin_intent` checks.
//!
//! `begin_intent` is a top-level instruction, and its segment is the instructions right after it:
//! the built instructions, then `end_intent` when the intent keeps its assertions. Its layout
//! states both, and they must be the ones that the implementation, the builder, and the intent's
//! options give. So a signer finds each intent's instructions from the `begin_intent` instructions
//! alone. Instructions outside every segment are unverified, and the signer reads them as they are.
//!
//! `begin_intent` runs before its segment, so a builder that it calls reads the state that the
//! simulation read: the state after the instructions before `begin_intent`.

use core::ops::Range;

use anchor_lang::prelude::*;
use pinocchio::sysvars::instructions::IntrospectedInstruction;
use solana_instruction::syscalls::get_stack_height;

use crate::error::RegistryError;
use crate::state::spec_address;

const TRANSACTION_LEVEL_STACK_HEIGHT: usize = 1;

/// The built instructions of a segment. [`BuiltSpan::new`] is its one constructor, and it refuses
/// an instruction that names the segment's scratch account. Only the registry writes that account,
/// and a program can pass it to the registry by CPI only when its own instruction names it.
pub struct BuiltSpan(Range<usize>);

impl BuiltSpan {
    /// `scratch` is the account that the segment's guards go to, or `None` with no guards.
    pub fn new(sysvar: &SysvarInstructions, first: usize, len: usize, scratch: Option<&Address>) -> Result<Self> {
        let range = span(sysvar, first, len)?;

        if let Some(scratch) = scratch {
            for position in range.clone() {
                require!(!names(&sysvar.load_instruction_at(position)?, scratch)?, RegistryError::ScratchInSpan);
            }
        }

        Ok(Self(range))
    }

    pub fn range(&self) -> &Range<usize> {
        &self.0
    }
}

fn names(instruction: &IntrospectedInstruction<'_>, address: &Address) -> Result<bool> {
    for account in 0..instruction.num_account_metas() {
        if instruction.get_instruction_account_at(account)?.key == *address {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Fails unless the instruction at `position` is the registry's `end_intent` with `scratch` as its
/// scratch account, so the guards that `begin_intent` writes are evaluated after the span.
pub fn check_end(sysvar: &SysvarInstructions, position: usize, scratch: &Address) -> Result<()> {
    require!(position < sysvar.num_instructions(), RegistryError::SpanPastEnd);

    let instruction = sysvar.load_instruction_at(position)?;
    let ends = *instruction.get_program_id() == crate::ID
        && instruction.get_instruction_data() == sdp_intents_spec::END_INTENT
        && instruction.get_instruction_account_at(1).is_ok_and(|account| account.key == *scratch);
    require!(ends, RegistryError::WrongAssert);

    Ok(())
}

/// Fails unless `begin_intent` runs as a top-level instruction.
pub fn check_top_level(sysvar: &SysvarInstructions) -> Result<()> {
    require!(get_stack_height() == TRANSACTION_LEVEL_STACK_HEIGHT, RegistryError::NotTopLevel);

    let program = sysvar.load_instruction_at(current(sysvar))?;
    require!(*program.get_program_id() == crate::ID, RegistryError::NotTopLevel);

    Ok(())
}

/// Fails when `begin_inner_intent` runs as a top-level instruction. Only a program that runs the
/// instructions by CPI calls it, and that program calls `end_intent` after them.
pub fn check_inner() -> Result<()> {
    require!(get_stack_height() > TRANSACTION_LEVEL_STACK_HEIGHT, RegistryError::InnerIntentAtTopLevel);

    Ok(())
}

/// The position after `begin_intent`.
pub fn first_after(sysvar: &SysvarInstructions) -> Result<usize> {
    current(sysvar).checked_add(1).ok_or(ProgramError::ArithmeticOverflow)
}

/// The positions of `len` instructions from `first`. A registry instruction that checks intents
/// among them would put one intent's instructions inside another's segment, so it fails.
pub fn span(sysvar: &SysvarInstructions, first: usize, len: usize) -> Result<Range<usize>> {
    let end = first.checked_add(len).ok_or(ProgramError::ArithmeticOverflow)?;
    require!(end <= sysvar.num_instructions(), RegistryError::SpanPastEnd);

    let registry_inside = (first..end).any(|position| {
        sysvar
            .load_instruction_at(position)
            .is_ok_and(|instruction| checks_intents(instruction.get_program_id(), instruction.get_instruction_data()))
    });

    require!(!registry_inside, RegistryError::RegistryInstructionInSpan);

    Ok(first..end)
}

/// Each account of the instructions in `range` with the role that `roles` gives it, in order.
/// `roles` holds one role for each account.
pub fn named(
    sysvar: &SysvarInstructions,
    range: &Range<usize>,
    mut roles: impl Iterator<Item = sdp_intents_spec::AccountRole>,
) -> Result<alloc::vec::Vec<sdp_intents_guards::Meta>> {
    let mut named = alloc::vec::Vec::new();

    for position in range.clone() {
        let instruction = sysvar.load_instruction_at(position)?;

        for account in 0..instruction.num_account_metas() {
            let address = spec_address(&instruction.get_instruction_account_at(account)?.key);
            let role = roles.next().ok_or(RegistryError::WrongBuilderRoles)?;

            named.push(sdp_intents_guards::Meta { address, role });
        }
    }

    Ok(named)
}

fn current(sysvar: &SysvarInstructions) -> usize {
    usize::from(sysvar.load_current_index())
}

/// A registry instruction other than an administration instruction or a change to a labels list.
/// Those can be an intent's instructions, such as an approval that the registry builder builds.
/// `begin_intent` and `begin_inner_intent` both classify their built instructions here.
pub fn checks_intents(program: &Address, data: &[u8]) -> bool {
    use crate::instruction as registry;

    const ADMINISTRATION: [&[u8]; 22] = [
        registry::AddLabels::DISCRIMINATOR,
        registry::RemoveLabels::DISCRIMINATOR,
        registry::ApproveImplementation::DISCRIMINATOR,
        registry::UnapproveImplementation::DISCRIMINATOR,
        registry::ApproveVersion::DISCRIMINATOR,
        registry::UnapproveVersion::DISCRIMINATOR,
        registry::SetHead::DISCRIMINATOR,
        registry::Remove::DISCRIMINATOR,
        registry::SetDeprecation::DISCRIMINATOR,
        registry::SetUpdateAuthority::DISCRIMINATOR,
        registry::SetApproveAuthority::DISCRIMINATOR,
        registry::SetApprovalPolicy::DISCRIMINATOR,
        registry::SetOrganizationAuthority::DISCRIMINATOR,
        registry::Publish::DISCRIMINATOR,
        registry::CreateInterface::DISCRIMINATOR,
        registry::CreateImplementation::DISCRIMINATOR,
        registry::CreateCircuit::DISCRIMINATOR,
        registry::CreateOrganization::DISCRIMINATOR,
        registry::SetRegistryAdmin::DISCRIMINATOR,
        registry::SetOrganizationsGated::DISCRIMINATOR,
        registry::SetDefinitionPaused::DISCRIMINATOR,
        registry::SetDefinitionPauseAuthority::DISCRIMINATOR,
    ];

    *program == crate::ID && !ADMINISTRATION.iter().any(|discriminator| data.starts_with(discriminator))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruction as registry;

    #[test]
    fn an_intent_endpoint_checks_intents_and_an_administration_call_does_not() {
        let intent_calls: [&[u8]; 4] = [
            registry::BeginIntent::DISCRIMINATOR,
            registry::BeginInnerIntent::DISCRIMINATOR,
            registry::EndIntent::DISCRIMINATOR,
            registry::LabelBunkerVault::DISCRIMINATOR,
        ];

        for data in intent_calls {
            assert!(checks_intents(&crate::ID, data));
            assert!(!checks_intents(&Address::new_from_array([1; 32]), data));
        }

        assert!(!checks_intents(&crate::ID, registry::ApproveImplementation::DISCRIMINATOR));
        assert!(!checks_intents(&crate::ID, registry::AddLabels::DISCRIMINATOR));
    }
}
