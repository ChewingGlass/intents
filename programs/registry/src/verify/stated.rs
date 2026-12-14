//! A stated intent input: an intent that the signer gives, such as a proposal's transaction. Its
//! implementation must be approved, and its message is its implementation's message with the
//! outputs of its build. A stated flow's message holds each step's, and each step's implementation
//! must be approved too.
//!
//! The registry checks the build that the planner passes as `{builder.intent}` ([`stated_build`]),
//! and renders from it. The interface index and the implementation index of the stated intent,
//! then of each step, end the instruction's accounts.
//!
//! [`stated_build`]: crate::verify::stated_build

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::account::Ref;
use sdp_intents_engine::{Payers, Recipe};
use sdp_intents_render::{stated_step_intent, Name, StatedIntent};
use sdp_intents_spec::builder::{StatedBuild, StatedStep, StatedSteps};
use sdp_intents_spec::builder_pin::BuilderPin;
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{Address as SpecAddress, Intent, RecipeKind};

use crate::error::RegistryError;
use crate::state::version;
use crate::verify::chain::PassedAccounts;
use crate::verify::check::{not_rendered, publisher};
use crate::verify::stated_build::StatedBuilds;
use crate::verify::{refused, registry};

/// What `begin_intent` passes for the stated intent.
pub struct Stated<'a> {
    /// The accounts before the nested intents' accounts, which hold the version accounts.
    pub own: &'a [AccountView],
    /// Two indexes for each stated intent, the steps of a stated flow included.
    pub indexes: &'a [AccountView],
    /// The build as a borsh `Vec<u8>`.
    pub build: &'a [u8],
    pub program_data: &'a [AccountView],
    pub scope: Option<&'a sdp_intents_spec::scope::Scope<'a>>,
}

/// Whether a begin call renders the stated intent's text. `begin_inner_intent` renders it, and the
/// calling program passes the publishers that the text names. `begin_intent` writes no text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatedText<'n> {
    Rendered { names: &'n [Name] },
    Skipped,
}

/// The data of one stated intent's version accounts, borrowed in place.
struct Loaded<'a> {
    interface: Ref<'a, [u8]>,
    implementation: Ref<'a, [u8]>,
}

struct Approval {
    kind: RecipeKind,
    pin: Option<BuilderPin>,
}

impl Stated<'_> {
    /// The stated intent's text, once each implementation is approved for its interface and each
    /// build is checked. A stated intent cannot opt out of approval. `None` when the recipe states no
    /// intent, or when `text` skips it.
    pub fn check(&self, recipe: &Recipe<'_>, text: StatedText<'_>) -> Result<Option<String>> {
        let stated = recipe.stated_intent().map_err(refused)?;
        let Some(stated) = stated else {
            require!(self.indexes.is_empty(), RegistryError::WrongWitness);

            return Ok(None);
        };

        let chain = PassedAccounts::borrow(self.own)?;
        let payer = recipe.stated_payer().map_err(refused)?;
        let builds = StatedBuilds {
            chain: &chain,
            payer: payer.map(|payer| chain.view(payer).ok_or(RegistryError::NoStatedPayer)).transpose()?,
            program_data: self.program_data,
        };
        let own = self.load(&chain, stated.document)?;
        let approval = self.approved(&own, stated.document, 0)?;
        let build = self.build.get(4..).ok_or(RegistryError::WrongWitness)?;

        if approval.kind != RecipeKind::Flow {
            require!(self.indexes.len() == 2, RegistryError::WrongWitness);
            let build = StatedBuild::read(build).map_err(refused_spec)?;
            builds.check([own.interface()?, own.implementation()?], stated.document, &build, approval.pin)?;
            let StatedText::Rendered { names } = text else { return Ok(None) };
            let stated = StatedIntent {
                interface: own.interface()?,
                implementation: own.implementation()?,
                intent: stated.document,
                outputs: build.outputs,
            };
            let publishers = [publisher(self.own, implementation(stated.implementation)?)?];

            return sdp_intents_render::stated_intent_message(&stated, &chain, names, &publishers)
                .map(Some)
                .map_err(not_rendered);
        }

        let flow = StatedIntent {
            interface: own.interface()?,
            implementation: own.implementation()?,
            intent: stated.document,
            outputs: &[],
        };

        self.check_flow(&flow, &builds, build, text)
    }

    fn check_flow(
        &self,
        flow: &StatedIntent<'_>,
        builds: &StatedBuilds<'_, '_>,
        build: &[u8],
        text: StatedText<'_>,
    ) -> Result<Option<String>> {
        let steps = StatedSteps::read(build).map_err(refused_spec)?;
        let expected = usize::try_from(steps.len())
            .ok()
            .and_then(|steps| steps.checked_add(1))
            .and_then(|intents| intents.checked_mul(2));
        require!(expected == Some(self.indexes.len()), RegistryError::WrongWitness);

        let mut approved = Vec::new();
        for (index, step) in steps.enumerate() {
            approved.push(self.check_step(flow, builds, index, step.map_err(refused_spec)?)?);
        }

        let StatedText::Rendered { names } = text else { return Ok(None) };
        let steps = approved.iter().map(ApprovedStep::view).collect::<Result<Vec<_>>>()?;
        let publishers = core::iter::once(flow)
            .chain(&steps)
            .map(|stated| publisher(self.own, implementation(stated.implementation)?))
            .collect::<Result<Vec<_>>>()?;

        sdp_intents_render::stated_flow_message(flow, &steps, builds.chain, names, &publishers)
            .map(Some)
            .map_err(not_rendered)
    }

    fn check_step<'v, 'a>(
        &self,
        flow: &StatedIntent<'_>,
        builds: &StatedBuilds<'_, 'v>,
        index: usize,
        step: StatedStep<'a>,
    ) -> Result<ApprovedStep<'v, 'a>> {
        let position = u8::try_from(index).map_err(|_| RegistryError::WrongWitness)?;
        let intent =
            stated_step_intent(flow.implementation, flow.intent, position, step.intent).map_err(not_rendered)?;
        let documents = self.load(builds.chain, &intent)?;
        let index = index.checked_add(1).ok_or(RegistryError::WrongWitness)?;
        let approval = self.approved(&documents, &intent, index)?;
        builds.check([documents.interface()?, documents.implementation()?], &intent, &step.build, approval.pin)?;

        Ok(ApprovedStep { documents, intent, outputs: step.build.outputs })
    }

    /// Both documents that `intent` names, from the version accounts among the passed accounts.
    fn load<'v>(&self, chain: &PassedAccounts<'v>, intent: &[u8]) -> Result<Loaded<'v>> {
        let parsed = Intent::parse(intent).map_err(|_| RegistryError::WrongWitness)?;
        let view = |kind: DocumentKind, id| {
            let address = sdp_intents_engine::version_address(kind, id).ok_or(RegistryError::WrongWitness)?;

            chain.view(&address).ok_or(RegistryError::WrongWitness)
        };
        let interface = version::load(view(DocumentKind::Interface, parsed.interface())?, DocumentKind::Interface)?;
        let implementation =
            version::load(view(DocumentKind::Implementation, parsed.implementation())?, DocumentKind::Implementation)?;

        Ok(Loaded { interface, implementation })
    }

    /// The intent's recipe kind, once its implementation is approved by the indexes at `position`.
    fn approved(&self, documents: &Loaded<'_>, intent: &[u8], position: usize) -> Result<Approval> {
        let nobody = SpecAddress::default();
        let payers = Payers { fee: &nobody, rent: &nobody };
        let recipe = Recipe::parse_published(documents.interface()?, documents.implementation()?, intent, payers)
            .map_err(refused)?;
        super::scope::check(self.scope, &recipe)?;
        let first = position.checked_mul(2).ok_or(RegistryError::WrongWitness)?;
        let [interface_index, implementation_index] =
            self.indexes.get(first..).and_then(|rest| rest.first_chunk::<2>()).ok_or(RegistryError::WrongWitness)?;
        let pin =
            registry::check_passed_indexes(interface_index, implementation_index, registry::DocumentIds::of(&recipe))?;
        let kind = recipe.implementation().recipe().map_err(refused_spec)?;

        Ok(Approval { kind, pin })
    }
}

struct ApprovedStep<'v, 'a> {
    documents: Loaded<'v>,
    intent: Cow<'a, [u8]>,
    outputs: &'a [u8],
}

impl ApprovedStep<'_, '_> {
    fn view(&self) -> Result<StatedIntent<'_>> {
        Ok(StatedIntent {
            interface: self.documents.interface()?,
            implementation: self.documents.implementation()?,
            intent: &self.intent,
            outputs: self.outputs,
        })
    }
}

impl Loaded<'_> {
    fn interface(&self) -> Result<&[u8]> {
        version::document(&self.interface)
    }

    fn implementation(&self) -> Result<&[u8]> {
        version::document(&self.implementation)
    }
}

fn implementation(document: &[u8]) -> Result<sdp_intents_spec::Implementation<'_>> {
    sdp_intents_spec::Implementation::parse_published(document).map_err(refused_spec)
}

fn refused_spec(error: sdp_intents_spec::SpecError) -> Error {
    refused(error.into())
}
