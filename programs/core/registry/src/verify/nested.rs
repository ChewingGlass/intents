//! The nested calls of a step: the `execute` that a multisig proposal stores, or each one that a
//! vote approves. Each runs later, when the multisig calls it, and it builds and checks its step then.
//! Here the registry checks that they are the calls that the step names, that their documents are
//! approved, and renders their texts. The four document accounts of each intent follow the step's
//! own accounts, in the order of the calls (`intents_spec::invocation::nested_call`).
//!
//! A nested intent cannot hold an intent of its own. Its `execute` data does not name its documents.
//! A vote binds them through the intent output, and a new stored message names them in its accounts.
//!
//! A static recipe that states an intent, such as a schedule, stores no `execute`. Nothing later
//! checks the outputs of its call, so the call holds the intent alone and its text prints each
//! output as unmeasured. The action of `guard.cancelSchedule` only leaves a counter, so it renders
//! under [`NestedRules::Cancelled`].

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Payers, Recipe, StoredCall};
use intents_render::{intent_outputs, Names, OutputValues, Values};
use intents_spec::builder::AccountMetaV1;
use intents_spec::invocation::nested_call::{NestedCalls, StoredExecute, NESTED_DOCUMENT_ACCOUNTS};
use intents_spec::registry::guard::CANCEL_SCHEDULE_INTERFACE_KEY;
use intents_spec::{Address as SpecAddress, IntentVersions, RecipeKind, Runs};

use crate::error::RegistryError;
use crate::instructions::StepCore;
use crate::state::index::ReleaseCutoff;
use crate::state::scope::ScopeAccount;
use crate::state::spec_address;
use crate::verify::build::StepBuild;
use crate::verify::chain::PassedAccounts;
use crate::verify::chained::ChainedMask;
use crate::verify::guard_calls;
use crate::verify::registry::{RecipeInputs, StepVersions};
use crate::verify::scope::LabelBook;
use crate::verify::text::not_rendered;
use crate::verify::{collect_with_capacity, refused, scope};

/// The accounts of a step after its own documents, split by what reads them.
pub struct StepAccounts<'a> {
    /// The recipe's accounts and the accounts that supplied instructions name.
    pub own: &'a [AccountView],
    pub nested: Vec<NestedCall<'a>>,
    pub program_data: &'a [AccountView],
}

impl<'a> StepAccounts<'a> {
    pub fn split(passed: &'a [AccountView], step: &StepCore<'a>) -> Result<Self> {
        let ordinary = passed.len().checked_sub(step.builder_program_data.count());
        let (rest, program_data) = passed.split_at(ordinary.ok_or(RegistryError::WrongStepAccounts)?);
        let calls = NestedCalls::parse(step.nested_calls).map_err(|_| RegistryError::WrongNestedIntent)?;
        let own = calls.len().checked_mul(NESTED_DOCUMENT_ACCOUNTS).and_then(|count| rest.len().checked_sub(count));
        let (own, documents) = rest.split_at(own.ok_or(RegistryError::WrongNestedIntent)?);
        let documents = documents.as_chunks::<NESTED_DOCUMENT_ACCOUNTS>().0;
        let count = calls.len();
        let nested = calls.zip(documents).map(|(call, documents)| {
            let call = call.map_err(|_| RegistryError::WrongNestedIntent)?;

            NestedCall::load(call.data, call.accounts, documents)
        });

        Ok(Self { own, nested: collect_with_capacity(count, nested)?, program_data })
    }
}

/// What a nested intent must pass besides its approval.
#[derive(Clone, Copy)]
pub enum NestedRules<'s> {
    /// `execute`: a vote may approve a message that nothing checks, such as one from the Squads app.
    Executed,
    /// A signed text: the scope must allow the nested intent, and an unchecked message fails. The
    /// principal's book serves its `in label book` limits.
    Rendered(&'s ScopeAccount, LabelBook<'s>),
    /// The action of a cancel, which renders with no approval, pause, version age or scope check.
    /// So no block, pause or removal of approval of the action can keep a schedule that its owner
    /// cancels.
    Cancelled,
}

pub struct NestedCall<'a> {
    data: &'a [u8],
    stored: StoredExecute<'a>,
    versions: StepVersions<'a>,
    version_addresses: IntentVersions,
}

/// What runs a nested call later: a stored `execute`, or nothing.
#[derive(Clone, Copy)]
enum Stored {
    Execute,
    Nothing,
}

/// The payer of a nested intent, which is not known until the intent runs.
const NOBODY: SpecAddress = SpecAddress([0; 32]);

/// A nested call that passed [`check`], with the recipe that its text renders from.
pub struct CheckedCall<'c> {
    outputs: OutputValues<'c>,
    recipe: Box<Recipe<'c>>,
}

impl<'a> NestedCall<'a> {
    /// A call that states `accounts` stores a new message, which must name the version accounts in
    /// `documents`. A call with no accounts names a stored message, whose intent output binds them.
    fn load(
        data: &'a [u8],
        accounts: &[AccountMetaV1],
        documents: &'a [AccountView; NESTED_DOCUMENT_ACCOUNTS],
    ) -> Result<Self> {
        let stored = StoredExecute::parse(data).map_err(|_| RegistryError::WrongNestedIntent)?;
        let [_, _, interface, implementation] = documents;
        let version_addresses = IntentVersions {
            interface: spec_address(interface.address()),
            implementation: spec_address(implementation.address()),
        };

        if !accounts.is_empty() {
            let indexes = stored.version_indexes().ok_or(RegistryError::WrongNestedIntent)?;
            let named = indexes.map(|index| accounts.get(index).map(|meta| meta.address));
            let expected = [version_addresses.interface, version_addresses.implementation].map(Some);
            require!(named == expected, RegistryError::NestedCallDiffers);
        }

        Ok(Self { data, stored, versions: StepVersions::load(documents.each_ref())?, version_addresses })
    }

    /// The intent output of a vote on this call.
    fn output(&self) -> [u8; 32] {
        StoredCall::Execute { data: self.data, versions: &self.version_addresses }.output()
    }

    /// Fails unless the intent is one that `execute` can run with no supplied instructions, and,
    /// under every rule but `Cancelled`, its documents are approved under `cutoff`.
    #[inline(never)]
    fn check(&self, rules: NestedRules<'_>, cutoff: &ReleaseCutoff, stored: Stored) -> Result<CheckedCall<'_>> {
        let step = self.stored.step();
        let outputs = match stored {
            Stored::Execute => OutputValues::Stated(step.outputs),
            Stored::Nothing if self.stored.states_only_its_intent() => OutputValues::Unmeasured,
            Stored::Nothing => return Err(RegistryError::NestedCallDiffers.into()),
        };
        let payers = Payers { fee: &NOBODY, rent: &NOBODY };
        let inputs = RecipeInputs {
            intent: step.intent,
            payers,
            builder_stated: step.builder_stated,
            unmeasured: ChainedMask::NONE,
        };
        let recipe = match rules {
            NestedRules::Cancelled => self.versions.unapproved_recipe(inputs)?,
            NestedRules::Executed | NestedRules::Rendered(..) => self.versions.boxed_recipe(inputs, cutoff)?,
        };

        let runs = recipe.implementation().runs().map_err(refused)? == Runs::Execute && !recipe.interface().is_read();
        let built = StepBuild::of(&recipe)?.rebuilt();
        require!(runs && built, RegistryError::WrongRecipeKind);
        refuse_nested(&recipe, outputs)?;

        match rules {
            NestedRules::Executed | NestedRules::Cancelled => Ok(()),
            NestedRules::Rendered(scope, book) => scope::check(scope, &recipe, ChainedMask::NONE, &book),
        }?;

        Ok(CheckedCall { outputs, recipe })
    }
}

impl CheckedCall<'_> {
    /// Writes the nested text, with the outer message's `names`. The text accounts hold the
    /// accounts that only the text reads, such as the mints of its amounts.
    #[inline(never)]
    fn write(&self, names: Names<'_>, text_accounts: &PassedAccounts<'_>, text: &mut Vec<u8>) -> Result<()> {
        let values = Values { outputs: self.outputs, names, ..Values::new(&self.recipe, text_accounts) };

        values.nested_into(text).map_err(not_rendered)
    }
}

/// Fails unless `nested` holds the calls that the recipe names. The recipe names one call by its
/// stated intent, or each call by its hash in the intent outputs. The calls keep the order of the
/// hashes. Only `execute` runs with a hash that no call has. `cutoff` is the outer step's.
pub fn check<'c>(
    recipe: &Recipe<'_>,
    outputs: &[u8],
    nested: &'c [NestedCall<'_>],
    rules: NestedRules<'_>,
    cutoff: &ReleaseCutoff,
) -> Result<Vec<CheckedCall<'c>>> {
    let stated = recipe.stated_intent().map_err(refused)?;
    let hashes = intent_outputs(recipe, outputs).map_err(|_| RegistryError::WrongOutputs)?;
    let stored = match (&stated, recipe.implementation().recipe().map_err(refused)?) {
        (Some(_), RecipeKind::Static) => Stored::Nothing,
        _ => Stored::Execute,
    };

    // A static cancel stores nothing that can run later, and `guard_calls::check` makes it call the
    // guard's cancel. A recipe that stores an `execute` keeps the checks of a run.
    let cancels = guard_calls::interface_key(recipe) == CANCEL_SCHEDULE_INTERFACE_KEY;
    let rules = match stored {
        Stored::Nothing if cancels => NestedRules::Cancelled,
        Stored::Nothing | Stored::Execute => rules,
    };

    match stated {
        Some(stated) => {
            let [call] = nested else { return Err(RegistryError::WrongNestedIntent.into()) };
            let same_intent = call.stored.step().intent == stated.bytes;
            require!(same_intent && stated.versions == call.version_addresses, RegistryError::NestedCallDiffers);
        }
        None => require!(nested.is_empty() || !hashes.is_empty(), RegistryError::WrongNestedIntent),
    }

    let mut unmatched = hashes.iter();
    let mut names = |call: &NestedCall<'_>| {
        let hash = call.output();

        unmatched.any(|output| *output == hash)
    };
    require!(hashes.is_empty() || nested.iter().all(&mut names), RegistryError::NestedCallDiffers);

    let may_skip = stated.is_none() && matches!(rules, NestedRules::Executed);
    require!(may_skip || hashes.is_empty() || hashes.len() == nested.len(), RegistryError::UncheckedOutput);

    nested.iter().map(|call| call.check(rules, cutoff, stored)).collect()
}

/// The nested texts of `nested`, one a line, or `None` for a step with no nested call.
pub fn text(
    nested: &[CheckedCall<'_>],
    names: Names<'_>,
    text_accounts: &PassedAccounts<'_>,
) -> Result<Option<String>> {
    let mut text = Vec::new();
    for (at, call) in nested.iter().enumerate() {
        if at > 0 {
            text.push(b'\n');
        }

        call.write(names, text_accounts, &mut text)?;
    }

    match nested.is_empty() {
        true => Ok(None),
        false => Ok(Some(String::from_utf8(text).map_err(|_| RegistryError::BadMessage)?)),
    }
}

/// Fails when the recipe names a nested call.
fn refuse_nested(recipe: &Recipe<'_>, outputs: OutputValues<'_>) -> Result<()> {
    let hashes = outputs.intent_hashes(recipe).map_err(|_| RegistryError::WrongOutputs)?;
    let stated = recipe.stated_intent().map_err(refused)?;
    require!(stated.is_none() && hashes.is_empty(), RegistryError::NestedIntent);

    Ok(())
}
