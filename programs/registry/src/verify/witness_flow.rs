//! The witness of a flow whose steps one stored transaction holds, such as a multisig proposal of a
//! stated flow. Each step is checked as a witness is, against its slice of the instructions, and must
//! be the flow's step at its position with the inputs that the flow binds. The text is the flow's
//! nested text, then each step's under it.
//!
//! The witness's own fields hold the flow: its intent, its two indexes and two versions, no chain, no
//! outputs, and no bumps. Its steps hold each step ([`StepArgsV1`]).

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_engine::{Payers, Recipe};
use sdp_intents_render::{stated_step_intent, Column, Values};
use sdp_intents_spec::builder::StepIntent;
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::RecipeKind;

use crate::error::RegistryError;
use crate::state::{spec_address, version};
use crate::verify::chain::PassedAccounts;
use crate::verify::check::{not_rendered, publisher};
use crate::verify::nested::{Part, Shown, StepOf};
use crate::verify::span::SpanInstruction;
use crate::verify::{refused, registry};

/// One step of a witnessed flow. `fixed` is the position of the step's two indexes and two versions
/// in the accounts after the witness's versions, and `chain_start` and `chain_len` place its chain
/// there. `instructions` is its count of the witness's instructions. Its intent is its exact
/// versions when it derives from the flow, or else the whole intent
/// (`sdp_intents_spec::builder::StepIntent::read_tagged`).
#[derive(AnchorDeserialize)]
#[cfg_attr(test, derive(AnchorSerialize))]
pub(crate) struct StepArgsV1<'a> {
    fixed: u8,
    chain_start: u8,
    chain_len: u8,
    instructions: u8,
    pub(crate) intent: &'a [u8],
    outputs: &'a [u8],
    bumps: &'a [u8],
    builder_bumps: &'a [u8],
}

/// The flow's nested text, with each step's under it.
pub(crate) fn check(
    flow: &Part<'_>,
    steps: &[StepArgsV1<'_>],
    built: &[SpanInstruction<'_>],
    accounts: &[AccountView],
    rent_payer: &AccountView,
    shown: Shown<'_>,
) -> Result<String> {
    let [interface_index, implementation_index, interface_version, implementation_version] = flow.fixed;
    let bare =
        flow.chain.is_empty() && flow.outputs.is_empty() && flow.bumps.is_empty() && flow.builder_bumps.is_empty();
    require!(bare, RegistryError::WrongWitness);

    let payer = spec_address(rent_payer.address());
    let interface_data = version::load(interface_version, DocumentKind::Interface)?;
    let implementation_data = version::load(implementation_version, DocumentKind::Implementation)?;
    let recipe = Recipe::parse_published(
        version::document(&interface_data)?,
        version::document(&implementation_data)?,
        flow.intent,
        Payers { fee: &payer, rent: &payer },
    )
    .map_err(refused)?;
    registry::check_passed_indexes(interface_index, implementation_index, registry::DocumentIds::of(&recipe))?;
    super::scope::check(shown.scope, &recipe)?;

    let implementation = recipe.implementation();
    let kind = implementation.recipe().map_err(|error| refused(error.into()))?;
    let named = implementation.steps().map_err(|error| refused(error.into()))?;
    require!(kind == RecipeKind::Flow, RegistryError::WrongWitness);

    check_step_count(steps, named.len())?;

    let mut remaining = built;
    let mut messages = Vec::new();

    for (position, step) in steps.iter().enumerate() {
        let position_byte = u8::try_from(position).map_err(|_| RegistryError::WrongWitness)?;
        let (slice, rest) =
            remaining.split_at_checked(usize::from(step.instructions)).ok_or(RegistryError::WrongWitness)?;
        remaining = rest;

        let fixed = accounts.get(usize::from(step.fixed)..).and_then(|rest| rest.first_chunk::<4>());
        let [interface_index, implementation_index, interface_version, implementation_version] =
            fixed.ok_or(RegistryError::WrongWitness)?;
        let chain_end = usize::from(step.chain_start).checked_add(usize::from(step.chain_len));
        let part = Part {
            intent: step.intent,
            outputs: step.outputs,
            bumps: step.bumps,
            builder_bumps: step.builder_bumps,
            fixed: [interface_index, implementation_index, interface_version, implementation_version],
            chain: chain_end
                .and_then(|end| accounts.get(usize::from(step.chain_start)..end))
                .ok_or(RegistryError::WrongWitness)?,
        };
        let tagged = StepIntent::read_tagged(step.intent).map_err(|_| RegistryError::WrongWitness)?;
        let step_intent =
            stated_step_intent(version::document(&implementation_data)?, flow.intent, position_byte, tagged)
                .map_err(|_| RegistryError::WrongWitness)?;
        let part = Part { intent: &step_intent, ..part };
        let step_of = StepOf { flow: *implementation, flow_intent: *recipe.intent(), step: position_byte };

        messages.push(part.check(slice, accounts, rent_payer, Some(&step_of), shown)?);
    }

    require!(remaining.is_empty(), RegistryError::WrongWitness);

    let chain = PassedAccounts::borrow(accounts)?;
    let values = Values { names: shown.names, ..Values::new(&recipe, &chain) };
    let publishers = [publisher(accounts, *implementation)?];
    let part = values.nested_part(&publishers, Column::Message, shown.checks).map_err(not_rendered)?;

    Ok(sdp_intents_render::flow_text(&part, &messages))
}

/// The output binds every step, so a step that the flow does not name would be bound but never
/// checked or shown.
fn check_step_count(steps: &[StepArgsV1<'_>], named: usize) -> Result<()> {
    require!(steps.len() == named, RegistryError::WrongWitness);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(intent: &[u8]) -> StepArgsV1<'_> {
        StepArgsV1 {
            fixed: 0,
            chain_start: 0,
            chain_len: 0,
            instructions: 1,
            intent,
            outputs: &[],
            bumps: &[],
            builder_bumps: &[],
        }
    }

    #[test]
    fn a_witnessed_flow_with_a_step_that_the_flow_does_not_name_fails() {
        let steps = [step(b"upgrade"), step(b"set idl"), step(b"trailing")];

        assert!(check_step_count(&steps[..2], 2).is_ok());
        assert!(check_step_count(&steps, 2).is_err());
        assert!(check_step_count(&steps[..1], 2).is_err());
    }
}
