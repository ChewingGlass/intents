//! The implementation identity, outcome, and checks of one signed intent, at the top of a message
//! or nested in an outer intent's outcome.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use sdp_intents_engine::Chain;
use sdp_intents_spec::mint::NATIVE_MINT_DECIMALS;
use sdp_intents_spec::{Address, Implementation, IntentOptions, RecipeKind};

use crate::template::{with_decimals, Column};
use crate::values::Values;
use crate::RenderError;

/// One intent's part of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessagePart {
    pub implementation: String,
    pub outcome: String,
    pub details: String,
    /// The payers that the `Rent:` and `Fee:` lines name. Only a transaction's text has them.
    #[cfg(not(target_os = "solana"))]
    pub payers: PayerNames,
}

/// How a transaction's text names its fee payer and its rent payer. A payer is `None` when it is the
/// intent's one signer input, which the outcome names already.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PayerNames {
    pub fee: Option<String>,
    pub rent: Option<String>,
}

impl MessagePart {
    /// The most that the rent payer spends, in SOL. A segment that creates no account states none.
    #[cfg(not(target_os = "solana"))]
    pub fn with_rent_cap(self, rent_cap: u64) -> Self {
        match rent_cap {
            0 => self,
            _ => {
                let rent = rent_text(rent_cap, self.payers.rent.as_deref());
                let details = match self.details.is_empty() {
                    true => rent,
                    false => format!("{}\n{rent}", self.details),
                };

                Self { details, ..self }
            }
        }
    }

    /// The canonical text that the registry checks against the owner's signature. A part with no
    /// details ends at its outcome.
    pub fn text(&self) -> String {
        match self.details.is_empty() {
            true => format!("{}\n\n{}", self.implementation, self.outcome),
            false => format!("{}\n\n{}\n\n{}", self.implementation, self.outcome, self.details),
        }
    }
}

/// What checks a nested intent's instructions when they run, in a later transaction than the one
/// that its outer intent's signer signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NestedChecks {
    /// A stored check runs the checks that the nested intent's options state.
    Own,
    /// Nothing checks them, such as a Squads transaction from the Squads app.
    Nothing,
}

/// Where an intent's part goes: at the top of a message, or nested in an outer intent's outcome.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Top,
    Nested(NestedChecks),
}

impl MessagePart {
    /// The part as a nested block: the id line, the outcome, then the checks, with no blank line
    /// between them. An outer template indents it under the placeholder that names it.
    pub fn nested_text(&self) -> String {
        [self.implementation.as_str(), &self.outcome, &self.details]
            .into_iter()
            .filter(|section| !section.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The nested text of a step under `flow`. A step whose checks are the flow's states none.
    fn nested_text_under(&self, flow: &MessagePart) -> String {
        match self.details == flow.details {
            true => MessagePart { details: String::new(), ..self.clone() }.nested_text(),
            false => self.nested_text(),
        }
    }
}

/// A nested flow: its own nested text, then each step's, indented under it.
pub fn flow_text(flow: &MessagePart, steps: &[MessagePart]) -> String {
    if repeats_implementation(steps) {
        return format!("{}\n{}", flow.nested_text(), indented(&grouped_steps(steps, &flow.details)));
    }

    let steps = steps.iter().map(|step| format!("\n{}", indented(&step.nested_text_under(flow))));

    core::iter::once(flow.nested_text()).chain(steps).collect()
}

#[cfg(not(target_os = "solana"))]
pub fn flow_steps_text(steps: &[MessagePart]) -> String {
    if repeats_implementation(steps) {
        return grouped_steps(steps, "");
    }

    steps.iter().map(MessagePart::text).collect::<Vec<_>>().join("\n\n")
}

fn repeats_implementation(steps: &[MessagePart]) -> bool {
    steps.windows(2).any(|pair| matches!(pair, [left, right] if left.implementation == right.implementation))
}

fn grouped_steps(steps: &[MessagePart], shared_checks: &str) -> String {
    let mut text = String::from("Steps:");
    let mut previous = "";

    for step in steps {
        if previous != step.implementation {
            text.push_str("\n  ");
            text.push_str(&step.implementation);
            previous = &step.implementation;
        }

        text.push_str("\n    > ");
        text.push_str(&step.outcome.replace('\n', "\n      "));

        if !step.details.is_empty() && step.details != shared_checks {
            text.push_str("\n    | ");
            text.push_str(&step.details.replace('\n', "\n      "));
        }
    }

    text
}

/// Each line of `text` two spaces in. A value holds no line break, so only the renderer starts a
/// line, and an indented line comes only from a nested block.
pub(crate) fn indented(text: &str) -> String {
    text.split('\n').map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n")
}

/// The `Rent:` line of a signed Vector text. `payer` is the printed name of the rent payer.
pub fn rent_line(rent_cap: u64, payer: &str) -> String {
    rent_text(rent_cap, Some(payer))
}

fn rent_text(rent_cap: u64, payer: Option<&str>) -> String {
    let from = payer.map_or_else(String::new, |payer| format!(" from {payer}"));

    format!("Rent: up to {} SOL{from}", sol(rent_cap))
}

/// Lamports as SOL, such as `0.00148844`.
pub fn sol(lamports: u64) -> String {
    with_decimals(lamports.to_string(), Some(NATIVE_MINT_DECIMALS))
}

/// Program recipes rebuild instructions. External builders permit only program and guarantee checks.
/// An intent that the chain checks fully, guarantees and rebuilt instructions, states nothing, so
/// the line shows only when a check is weaker.
#[cfg(not(target_os = "solana"))]
pub fn checks_text(implementation: Implementation<'_>, options: IntentOptions) -> Result<String, RenderError> {
    checked_text(implementation, options, Place::Top)
}

/// A nested intent states its checks even when they are full. They run in a later transaction,
/// only when a stored check runs them, so the text says whether one does. A nested flow states the
/// checks of a step that rebuilds its instructions, which each such step shares.
fn checked_text(
    implementation: Implementation<'_>,
    options: IntentOptions,
    place: Place,
) -> Result<String, RenderError> {
    if place == Place::Nested(NestedChecks::Nothing) {
        return Ok("Checked: none".to_owned());
    }

    let url = || printable(implementation.url()?);
    let (builder, rebuilt) = match implementation.recipe()? {
        RecipeKind::Static | RecipeKind::Program => (String::new(), true),
        RecipeKind::Remote => (format!("\nBuilder: {}", url()?), false),
        RecipeKind::RemoteTransaction => (format!("\nBuilder: {} (signed transaction)", url()?), false),
        RecipeKind::Shielded => ("\nBuilder: private spend".to_owned(), false),
        RecipeKind::Flow if place != Place::Top => (String::new(), true),
        RecipeKind::Flow => return Err(RenderError::FlowRecipe),
        RecipeKind::Read | RecipeKind::RemoteOutputs => {
            return Err(RenderError::Engine(sdp_intents_engine::EngineError::ReadRecipe))
        }
    };
    let instructions = if rebuilt { "instructions" } else { "programs" };
    let checked = match (options.verify_intent, options.assertions) {
        (true, true) if rebuilt && place == Place::Top => return Ok(String::new()),
        (true, true) => format!("guarantees, {instructions}"),
        (true, false) => instructions.to_owned(),
        (false, true) => "guarantees".to_owned(),
        (false, false) => "none (simulation only)".to_owned(),
    };

    Ok(format!("Checked: {checked}{builder}"))
}

/// The display name of a known network. An unknown network retains its genesis hash.
pub fn network_name(cluster: &str) -> &str {
    match cluster {
        "mainnet" => "Mainnet",
        "devnet" => "Devnet",
        "testnet" => "Testnet",
        other => other,
    }
}

/// Template values contain printable ASCII. Only the renderer can add line breaks.
pub fn printable(bytes: &[u8]) -> Result<&str, RenderError> {
    let text = core::str::from_utf8(bytes).map_err(|_| RenderError::UnsafeText)?;

    match text.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        true => Ok(text),
        false => Err(RenderError::UnsafeText),
    }
}

impl<C: Chain> Values<'_, '_, C> {
    /// The organization name comes from its registry account. The implementation fixes the interface.
    pub fn message(&self, organization: &str) -> Result<MessagePart, RenderError> {
        self.message_in(organization, Column::Message)
    }

    pub fn message_in(&self, organization: &str, column: Column) -> Result<MessagePart, RenderError> {
        self.part(organization, column, Place::Top)
    }

    /// The part of a nested intent, whose [`MessagePart::nested_text`] an outer message prints. Its
    /// id is the publisher's name in `publishers`, and the name and version of the implementation.
    /// A flow's part states the checks that its steps share (`flow_text`).
    pub fn nested_part(
        &self,
        publishers: &[Publisher],
        column: Column,
        checks: NestedChecks,
    ) -> Result<MessagePart, RenderError> {
        let implementation = self.recipe.implementation();
        let organization = Publisher::name_of(publishers, &implementation.id().publisher)?;

        match implementation.recipe()? {
            RecipeKind::Flow => Ok(MessagePart {
                implementation: implementation_id(organization, *implementation)?,
                outcome: self.render(implementation.message()?, column)?,
                details: checked_text(*implementation, self.recipe.intent().options()?, Place::Nested(checks))?,
                #[cfg(not(target_os = "solana"))]
                payers: PayerNames::default(),
            }),
            RecipeKind::Static
            | RecipeKind::Program
            | RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::Shielded
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => self.part(organization, column, Place::Nested(checks)),
        }
    }

    fn part(&self, organization: &str, column: Column, place: Place) -> Result<MessagePart, RenderError> {
        let implementation = self.recipe.implementation();
        let rendered = self.render(implementation.message()?, column)?;

        let checks = checked_text(*implementation, self.recipe.intent().options()?, place)?;

        Ok(MessagePart {
            implementation: implementation_id(organization, *implementation)?,
            outcome: rendered,
            details: checks,
            #[cfg(not(target_os = "solana"))]
            payers: PayerNames::default(),
        })
    }

    /// The part of a transaction's text, with the payers that its `Rent:` and `Fee:` lines name.
    #[cfg(not(target_os = "solana"))]
    pub fn transaction_part(&self, organization: &str, column: Column) -> Result<MessagePart, RenderError> {
        let payers = self.recipe.payers();
        let payers =
            PayerNames { fee: self.payer_name(payers.fee, column)?, rent: self.payer_name(payers.rent, column)? };

        Ok(MessagePart { payers, ..self.message_in(organization, column)? })
    }

    /// `payer` as the text names it, or `None` when it is the intent's one signer input.
    #[cfg(not(target_os = "solana"))]
    fn payer_name(&self, payer: &Address, column: Column) -> Result<Option<String>, RenderError> {
        let signers = self.recipe.present_signers()?.map(|signer| signer.map(|signer| signer.address));
        let signers = signers.collect::<Result<Vec<Address>, _>>()?;

        if signers.iter().all(|signer| signer == payer) && !signers.is_empty() {
            return Ok(None);
        }

        Ok(Some(self.named(payer, column).unwrap_or_else(|| crate::base58(payer))))
    }
}

/// `organization/name@version`, the line that names one implementation document.
fn implementation_id(organization: &str, implementation: Implementation<'_>) -> Result<String, RenderError> {
    Ok(format!("{organization}/{}@{}", printable(implementation.name()?)?, implementation.id().version))
}

/// An organization's name, as its registry account at `address` holds it. A caller reads each from
/// the account, and a nested intent's id takes the one at its implementation's publisher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publisher {
    pub address: Address,
    pub name: String,
}

impl Publisher {
    fn name_of<'p>(publishers: &'p [Publisher], address: &Address) -> Result<&'p str, RenderError> {
        let publisher = publishers.iter().find(|publisher| publisher.address == *address);

        publisher.map(|publisher| publisher.name.as_str()).ok_or(RenderError::Unresolved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(implementation: &str, details: &str) -> MessagePart {
        MessagePart {
            implementation: implementation.into(),
            outcome: "outcome".into(),
            details: details.into(),
            payers: PayerNames::default(),
        }
    }

    #[test]
    fn a_flow_step_states_only_checks_that_differ_from_the_flow() {
        let full = "Checked: guarantees, instructions";
        let remote = "Checked: guarantees, programs\nBuilder: https://builder.example";
        let text = flow_text(&part("flow", full), &[part("rebuilt", full), part("remote", remote)]);

        let expected = format!(
            "flow\noutcome\n{full}\n  rebuilt\n  outcome\n  remote\n  outcome\n  {}",
            remote.replace('\n', "\n  ")
        );
        assert_eq!(text, expected);
    }

    #[test]
    fn a_flow_groups_consecutive_steps_with_the_same_exact_implementation() {
        let flow = part("flow", "");
        let steps = [part("send@1", ""), part("send@1", ""), part("send@2", "different checks"), part("send@1", "")];
        let text = flow_text(&flow, &steps);

        assert_eq!(
            text,
            "flow\noutcome\n  Steps:\n    send@1\n      > outcome\n      > outcome\n    send@2\n      > outcome\n      | different checks\n    send@1\n      > outcome"
        );
    }
}
