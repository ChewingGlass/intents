//! The inputs of a step that read a landed output of an earlier step. The step states zero for one,
//! so each reader takes the reference in place of the amount.

use intents_engine::{Chain, Payers, Recipe};
use intents_render::{printable, ChainedText};
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Intent, Interface, SpecError};

use crate::chained::unmeasured_inputs;
use crate::PlanError;

use super::decode::{account, document};
use super::message::state_recipe_accounts;
use super::{DecodedVerify, VerifyError, INTERFACE_VERSION};

/// A chained input, and the step that states the output that it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ChainedSource<'t> {
    pub(super) reference: ChainedInputV1,
    pub(super) interface_version: Address,
    intent: &'t [u8],
}

impl<'t> ChainedSource<'t> {
    /// `None` when `reference` names no step of `earlier`.
    pub(super) fn of(reference: ChainedInputV1, earlier: &[DecodedVerify<'t>]) -> Option<Self> {
        let source = earlier.get(usize::from(reference.step))?;

        Some(Self { reference, interface_version: account(source, INTERFACE_VERSION).ok()?, intent: source.intent })
    }

    /// The words of the input. `None` until `chain` holds the source's interface.
    fn text<'c, C: Chain>(&self, chain: &'c C) -> Result<Option<ChainedText<'c>>, VerifyError> {
        let Some(account) = chain.account(&self.interface_version) else { return Ok(None) };
        let intent = Intent::parse(self.intent).map_err(PlanError::from)?;
        let interface = document(&self.interface_version, &account, DocumentKind::Interface, intent.interface())?;
        let interface = Interface::parse(interface).map_err(PlanError::from)?;
        let outputs = interface.landed_outputs().map_err(PlanError::from)?;
        let output = outputs.get(usize::from(self.reference.output)).ok_or(PlanError::from(SpecError::BadIndex))?;
        let name = interface.text(output.name).map_err(PlanError::from)?;

        Ok(Some(ChainedText {
            input: self.reference.input,
            output: printable(name).map_err(PlanError::from)?,
            step: usize::from(self.reference.step),
        }))
    }
}

impl DecodedVerify<'_> {
    pub(super) fn chained_inputs(&self) -> Vec<ChainedInputV1> {
        self.chained.iter().map(|source| source.reference).collect()
    }

    /// `None` until `chain` holds the interface of each source.
    pub(super) fn chained_texts<'c, C: Chain>(
        &self,
        chain: &'c C,
    ) -> Result<Option<Vec<ChainedText<'c>>>, VerifyError> {
        let texts = self.chained.iter().map(|source| source.text(chain)).collect::<Result<Vec<_>, _>>()?;

        Ok(texts.into_iter().collect())
    }

    /// The step's recipe over `whole`, its intent with every private input.
    pub(super) fn recipe<'a>(
        &self,
        interface: &'a [u8],
        implementation: &'a [u8],
        whole: &'a [u8],
        payers: Payers<'a>,
    ) -> Result<Recipe<'a>, VerifyError> {
        let references = self.chained_inputs();
        let unmeasured = unmeasured_inputs(&references).map_err(PlanError::from)?;
        let recipe = match references.is_empty() {
            true => Recipe::parse(interface, implementation, whole, payers),
            false => Recipe::parse_unmeasured(interface, implementation, whole, payers, unmeasured),
        };
        let mut recipe = recipe.map_err(PlanError::from)?;
        state_recipe_accounts(&mut recipe, self)?;

        Ok(recipe)
    }
}
