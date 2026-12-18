//! A stated intent input: an intent that the signer gives, such as a proposal's transaction. Its
//! implementation must be approved, and its message is its implementation's message with the
//! outputs of its build.
//!
//! The registry checks the build that the planner passes as `{builder.intent}` ([`stated_build`]),
//! and renders from it. The interface index and the implementation index of the stated intent end
//! the instruction's accounts.
//!
//! [`stated_build`]: crate::verify::stated_build

use alloc::string::String;

use anchor_lang::prelude::*;
use intents_engine::{Payers, Recipe};
use intents_render::{Name, StatedIntent};
use intents_spec::builder::pin::BuilderPin;
use intents_spec::builder::StatedBuild;
use intents_spec::wire::DocumentKind;
use intents_spec::{Address as SpecAddress, Intent};
use pinocchio::account::Ref;

use crate::error::RegistryError;
use crate::state::version;
use crate::verify::chain::PassedAccounts;
use crate::verify::stated_build::StatedBuilds;
use crate::verify::text::{not_rendered, publisher};
use crate::verify::{refused, registry};

/// What a check passes for the stated intent.
pub struct Stated<'a> {
    /// The accounts before the nested intents' accounts, which hold the version accounts.
    pub own: &'a [AccountView],
    /// The stated intent's interface index and implementation index.
    pub indexes: &'a [AccountView],
    /// The build as a borsh `Vec<u8>`.
    pub build: &'a [u8],
    pub program_data: &'a [AccountView],
    pub scope: Option<&'a intents_spec::registry::scope::Scope<'a>>,
}

/// Whether a check renders the stated intent's text. `check_render` and `check_direct` render it.
/// `execute` and `begin_inner_intent` write no text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatedText<'n> {
    /// `text_accounts` hold the accounts that only the text reads, such as the publisher's organization.
    Rendered {
        names: &'n [Name],
        text_accounts: &'n [AccountView],
    },
    Skipped,
}

/// The data of one stated intent's version accounts, borrowed in place.
struct Loaded<'a> {
    interface: Ref<'a, [u8]>,
    implementation: Ref<'a, [u8]>,
}

impl Stated<'_> {
    /// The stated intent's text, once each implementation is approved for its interface and each
    /// build is checked. A stated intent cannot opt out of approval. `None` when the recipe states no
    /// intent, or when `text` skips it.
    pub fn check(&self, recipe: &Recipe<'_>, text: StatedText<'_>) -> Result<Option<String>> {
        let stated = recipe.stated_intent().map_err(refused)?;
        let Some(stated) = stated else {
            require!(self.indexes.is_empty(), RegistryError::WrongNestedIntent);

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
        let pin = self.approved(&own, stated.document)?;
        let build = self.build.get(4..).ok_or(RegistryError::WrongNestedIntent)?;
        let build = StatedBuild::read(build).map_err(refused_spec)?;
        builds.check([own.interface()?, own.implementation()?], stated.document, &build, pin)?;

        let StatedText::Rendered { names, text_accounts } = text else { return Ok(None) };
        let stated = StatedIntent {
            interface: own.interface()?,
            implementation: own.implementation()?,
            intent: stated.document,
            outputs: build.outputs,
        };
        let publishers = [publisher(text_accounts, implementation(stated.implementation)?)?];
        let text_chain = PassedAccounts::borrow(text_accounts)?;

        intents_render::stated_intent_message(&stated, &text_chain, names, &publishers).map(Some).map_err(not_rendered)
    }

    /// Both documents that `intent` names, from the version accounts among the passed accounts.
    fn load<'v>(&self, chain: &PassedAccounts<'v>, intent: &[u8]) -> Result<Loaded<'v>> {
        let parsed = Intent::parse(intent).map_err(|_| RegistryError::WrongNestedIntent)?;
        let view = |kind: DocumentKind, id| {
            let address = intents_engine::version_address(kind, id).ok_or(RegistryError::WrongNestedIntent)?;

            chain.view(&address).ok_or(RegistryError::WrongNestedIntent)
        };
        let interface = version::load(view(DocumentKind::Interface, parsed.interface())?, DocumentKind::Interface)?;
        let implementation =
            version::load(view(DocumentKind::Implementation, parsed.implementation())?, DocumentKind::Implementation)?;

        Ok(Loaded { interface, implementation })
    }

    /// The builder pin of the intent's implementation, once the passed indexes approve it.
    fn approved(&self, documents: &Loaded<'_>, intent: &[u8]) -> Result<Option<BuilderPin>> {
        let nobody = SpecAddress::default();
        let payers = Payers { fee: &nobody, rent: &nobody };
        let recipe = Recipe::parse_published(documents.interface()?, documents.implementation()?, intent, payers)
            .map_err(refused)?;
        super::scope::check(self.scope, &recipe)?;
        let [interface_index, implementation_index] = self.indexes else {
            return Err(RegistryError::WrongNestedIntent.into());
        };

        registry::check_passed_indexes(interface_index, implementation_index, registry::DocumentIds::of(&recipe))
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

fn implementation(document: &[u8]) -> Result<intents_spec::Implementation<'_>> {
    intents_spec::Implementation::parse_published(document).map_err(refused_spec)
}

fn refused_spec(error: intents_spec::SpecError) -> Error {
    refused(error.into())
}
