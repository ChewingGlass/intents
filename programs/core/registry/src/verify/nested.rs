//! The nested call of a step: the `execute` that a multisig proposal stores, or that a vote
//! approves. It runs later, when the multisig calls it, and it builds and checks its step then.
//! Here the registry checks that it is the call that the step names, that its documents are
//! approved, and renders its text. The four document accounts of its intent follow the step's own
//! accounts (`intents_spec::invocation::nested_call`).
//!
//! A nested intent cannot hold an intent of its own.

use alloc::string::String;

use anchor_lang::prelude::*;
use intents_engine::{Payers, Recipe, StoredCall};
use intents_render::{intent_outputs, nested_intent_text, Name, NestedIntent};
use intents_spec::invocation::nested_call::{NestedCallView, StoredExecute, NESTED_DOCUMENT_ACCOUNTS};
use intents_spec::{Address as SpecAddress, RecipeKind, Runs};

use crate::error::RegistryError;
use crate::instructions::StepArgs;
use crate::state::scope::ScopeAccount;
use crate::verify::chain::PassedAccounts;
use crate::verify::registry::{ApprovedVersions, StatedBumps};
use crate::verify::text::{not_rendered, publisher};
use crate::verify::{recipe_kind, refused, scope};

/// The accounts of a step after its own documents, split by what reads them.
pub struct StepAccounts<'a> {
    /// The recipe's accounts and the accounts that supplied instructions name.
    pub own: &'a [AccountView],
    pub nested: Option<NestedCall<'a>>,
    pub program_data: &'a [AccountView],
}

impl<'a> StepAccounts<'a> {
    pub fn split(passed: &'a [AccountView], step: &StepArgs<'a>) -> Result<Self> {
        let ordinary = passed.len().checked_sub(step.builder_program_data.count());
        let (rest, program_data) = passed.split_at(ordinary.ok_or(RegistryError::WrongStepAccounts)?);

        if step.nested_call.is_empty() {
            return Ok(Self { own: rest, nested: None, program_data });
        }

        let (own, documents) =
            rest.split_last_chunk::<NESTED_DOCUMENT_ACCOUNTS>().ok_or(RegistryError::WrongNestedIntent)?;

        Ok(Self { own, nested: Some(NestedCall::load(step.nested_call, documents)?), program_data })
    }
}

/// What a nested intent must pass besides its approval.
#[derive(Clone, Copy)]
pub enum NestedRules<'s> {
    /// `execute`: a vote may approve a message that nothing checks, such as one from the Squads app.
    Executed,
    /// A signed text: the scope must allow the nested intent, and an unchecked message fails.
    Rendered(&'s ScopeAccount),
}

pub struct NestedCall<'a> {
    data: &'a [u8],
    stored: StoredExecute<'a>,
    versions: ApprovedVersions<'a>,
}

impl<'a> NestedCall<'a> {
    fn load(bytes: &'a [u8], documents: &'a [AccountView; NESTED_DOCUMENT_ACCOUNTS]) -> Result<Self> {
        let call = NestedCallView::parse(bytes).map_err(|_| RegistryError::WrongNestedIntent)?;
        let stored = StoredExecute::parse(call.data).map_err(|_| RegistryError::WrongNestedIntent)?;

        Ok(Self { data: call.data, stored, versions: ApprovedVersions::load(documents.each_ref())? })
    }

    /// The instruction data of the stored `execute`.
    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    /// Fails unless the documents are approved and the intent is one that `execute` can run with
    /// no supplied instructions.
    #[inline(never)]
    fn check(&self, rules: NestedRules<'_>) -> Result<()> {
        let nobody = SpecAddress::default();
        let step = self.stored.step();
        let bumps = StatedBumps { implementation: step.bumps, builder: step.builder_bumps };
        let payers = Payers { fee: &nobody, rent: &nobody };
        let recipe = self.versions.recipe(step.intent, payers, bumps)?.recipe;

        let runs = self.versions.runs()? == Runs::Execute && !recipe.interface().is_read();
        let built = matches!(recipe_kind(&recipe)?, RecipeKind::Static | RecipeKind::Program);
        require!(runs && built, RegistryError::WrongRecipeKind);
        refuse_nested(&recipe, step.outputs)?;

        match rules {
            NestedRules::Executed => Ok(()),
            NestedRules::Rendered(scope) => scope::check(Some(scope), &recipe),
        }
    }

    /// The nested text, with the outer message's `names`. `text_accounts` hold the accounts that
    /// only the text reads, such as the publisher's organization.
    #[inline(never)]
    pub fn text(&self, names: &[Name], text_accounts: &[AccountView]) -> Result<String> {
        let step = self.stored.step();
        let nested = NestedIntent {
            interface: self.versions.interface.as_slice(),
            implementation: self.versions.implementation.as_slice(),
            intent: step.intent,
            outputs: step.outputs,
        };
        let implementation = intents_spec::Implementation::parse_published(nested.implementation)
            .map_err(|error| refused(error.into()))?;
        let publishers = [publisher(text_accounts, implementation)?];

        nested_intent_text(&nested, &PassedAccounts::borrow(text_accounts)?, names, &publishers).map_err(not_rendered)
    }
}

/// Fails unless `nested` is the call that the recipe names. The recipe names a call by its stated
/// intent, or by an intent output, which is the hash of the call.
pub fn check(
    recipe: &Recipe<'_>,
    outputs: &[u8],
    nested: Option<&NestedCall<'_>>,
    rules: NestedRules<'_>,
) -> Result<()> {
    let stated = recipe.stated_intent().map_err(refused)?;
    let hashes = intent_outputs(recipe, outputs).map_err(|_| RegistryError::WrongOutputs)?;
    let Some(nested) = nested else {
        let checked = matches!(rules, NestedRules::Executed) || hashes.is_empty();
        require!(stated.is_none(), RegistryError::WrongNestedIntent);
        require!(checked, RegistryError::UncheckedOutput);

        return Ok(());
    };
    require!(stated.is_some() || !hashes.is_empty(), RegistryError::WrongNestedIntent);

    let hash = StoredCall::Execute(nested.data).output();
    let holds_the_stated = stated.is_none_or(|stated| stated == nested.stored.step().intent);
    require!(holds_the_stated && hashes.iter().all(|output| *output == hash), RegistryError::NestedCallDiffers);

    nested.check(rules)
}

/// Fails when the recipe names a nested call.
pub fn refuse_nested(recipe: &Recipe<'_>, outputs: &[u8]) -> Result<()> {
    let hashes = intent_outputs(recipe, outputs).map_err(|_| RegistryError::WrongOutputs)?;
    let stated = recipe.stated_intent().map_err(refused)?;
    require!(stated.is_none() && hashes.is_empty(), RegistryError::NestedIntent);

    Ok(())
}
