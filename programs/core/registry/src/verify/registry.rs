//! The registry part of a check: the indexes name the documents, neither is paused, the
//! implementation version is approved, and both versions are old enough for the governing scope.
//! No intent can waive the approval.
//! [`check_passed_indexes`] also checks the kinds of the indexes and the interface of the
//! implementation index. Every intent that a check uses passes its two indexes here: its own, and
//! its nested call's. So one paused flag stops both.
//!
//! The engine's `bind` checks that the documents are the ones that the intent names. A version
//! account that the registry owns holds the document of the id in it, because `publish` creates
//! it only at the address of that id. So no address needs to be derived here.

use alloc::boxed::Box;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::AnchorAccount;
use intents_engine::{Payers, PresentSigner, Recipe, Resolution};
use intents_spec::builder::pin::BuilderPin;
use intents_spec::wire::{Accounts, DocumentIdV1};
use intents_spec::{Address as SpecAddress, Implementation, Interface, RecipeKind};

use crate::error::RegistryError;
use crate::state::index::{ImplementationIndex, Index, InterfaceIndex, ReleaseCutoff};
use crate::state::version::{ImplementationVersion, InterfaceVersion};
use crate::state::{compare_versions, spec_address, stored_version};
use crate::verify::chain::PassedAccounts;
use crate::verify::chained::ChainedMask;
use crate::verify::{recipe_kind, refused};

/// The two version accounts of an intent, borrowed in place, and its two indexes. Nothing is approved
/// until [`StepVersions::recipe`] checks the indexes.
pub struct StepVersions<'v> {
    indexes: [&'v AccountView; 2],
    pub interface: InterfaceVersion,
    pub implementation: ImplementationVersion,
}

/// A recipe that the indexes approve. The recipe is on the heap, because a caller's stack frame
/// cannot hold the copies that a move makes.
pub struct ApprovedRecipe<'d> {
    recipe: Box<Recipe<'d>>,
    pin: Option<BuilderPin>,
}

/// An approved recipe whose accounts resolved to the accounts at their places in the
/// implementation's table, with each signer input that the intent holds. `table` is those accounts.
pub struct ResolvedRecipe<'d> {
    recipe: Box<Recipe<'d>>,
    pin: Option<BuilderPin>,
    table: &'d [AccountView],
    signers: Vec<PresentSigner>,
    signer_inputs: Vec<SpecAddress>,
}

impl<'v> StepVersions<'v> {
    /// `fixed` is the interface index, the implementation index, the interface version, then the
    /// implementation version.
    pub fn load(fixed: [&'v AccountView; 4]) -> Result<Self> {
        let [interface_index, implementation_index, interface, implementation] = fixed;

        Ok(Self {
            indexes: [interface_index, implementation_index],
            interface: InterfaceVersion::load(*interface)?,
            implementation: ImplementationVersion::load(*implementation)?,
        })
    }

    /// The ids of the interface and the implementation, before any approval check. A guard's claim
    /// names them, and the step checks the approval later in the same call.
    pub fn ids(&self) -> Result<[DocumentIdV1; 2]> {
        let interface = Interface::parse_published(self.interface.as_slice());
        let implementation = Implementation::parse_published(self.implementation.as_slice());

        Ok([*interface.map_err(refused)?.id(), *implementation.map_err(refused)?.id()])
    }

    /// The recipe of `intent`, once the indexes approve it under `cutoff`. It states `builder_stated`
    /// to a builder. `unmeasured` marks each input whose amount is not known yet.
    pub fn recipe<'d>(
        &'d self,
        intent: &'d [u8],
        payers: Payers<'d>,
        builder_stated: &[u8],
        unmeasured: ChainedMask,
        cutoff: &ReleaseCutoff,
    ) -> Result<ApprovedRecipe<'d>> {
        let recipe = self.unapproved_recipe(intent, payers, builder_stated, unmeasured)?;

        let [interface_index, implementation_index] = self.indexes;
        let pin = check_passed_indexes(interface_index, implementation_index, DocumentIds::of(&recipe), cutoff)?;

        Ok(ApprovedRecipe { recipe, pin })
    }

    /// The recipe of `intent` before any check of the indexes. Only a text that renders an action
    /// and approves nothing reads it.
    pub fn unapproved_recipe<'d>(
        &'d self,
        intent: &'d [u8],
        payers: Payers<'d>,
        builder_stated: &[u8],
        unmeasured: ChainedMask,
    ) -> Result<Box<Recipe<'d>>> {
        let interface = self.interface.as_slice();
        let implementation = self.implementation.as_slice();
        let recipe = Recipe::parse_unmeasured(interface, implementation, intent, payers, unmeasured.0);
        let mut recipe = Box::new(recipe.map_err(refused)?);
        recipe.check_implemented(self.implementation.implements_inputs).map_err(refused)?;
        recipe.state_to_builder(builder_stated).map_err(refused)?;

        Ok(recipe)
    }
}

impl<'d> ApprovedRecipe<'d> {
    pub fn recipe(&self) -> &Recipe<'d> {
        &self.recipe
    }

    pub fn into_recipe(self) -> Box<Recipe<'d>> {
        self.recipe
    }

    /// One `resolve` completes, because every account is in the instruction. Each resolved address
    /// must be the account at its place in the implementation's table.
    pub fn resolve(self, chain: &PassedAccounts<'d>) -> Result<ResolvedRecipe<'d>> {
        let Self { mut recipe, pin } = self;
        if let Resolution::Missing(_) = recipe.resolve(chain).map_err(refused)? {
            return Err(RegistryError::WrongRecipeAccount.into());
        }

        let table_len = recipe.implementation().accounts().map_err(refused)?.len();
        let program_recipe = recipe_kind(&recipe)? == RecipeKind::Program;
        let passed = chain.views.len();
        require!(passed == table_len || (program_recipe && passed > table_len), RegistryError::WrongRecipeAccount);

        let table = chain.views.get(..table_len).ok_or(RegistryError::WrongRecipeAccount)?;
        let matches = (0u8..)
            .map(intents_spec::Index::new)
            .zip(table)
            .all(|(account, view)| recipe.address(account).is_some_and(|address| view.address().as_ref() == address.0));
        require!(matches, RegistryError::WrongRecipeAccount);

        let signers = present_signers(&recipe)?;
        let signer_inputs = signers.iter().map(|signer| signer.address).collect();

        Ok(ResolvedRecipe { recipe, pin, table, signers, signer_inputs })
    }

    /// The recipe with each account of the implementation's table taken from `chain`. Nothing is
    /// derived or compared, so only a text pass whose `execute` resolves the same table later in
    /// the transaction uses it.
    pub fn take_passed_accounts(self, chain: &[AccountView]) -> Result<Box<Recipe<'d>>> {
        let mut recipe = self.recipe;
        recipe.state_table_accounts(chain.iter().map(|view| spec_address(view.address()))).map_err(refused)?;

        Ok(recipe)
    }
}

/// Each signer input that the intent holds.
pub fn present_signers(recipe: &Recipe<'_>) -> Result<Vec<PresentSigner>> {
    let signers = recipe.present_signers().map_err(refused)?.map(|signer| signer.map_err(refused));

    signers.collect()
}

impl<'d> ResolvedRecipe<'d> {
    pub fn recipe(&self) -> &Recipe<'d> {
        &self.recipe
    }

    pub fn into_recipe(self) -> Box<Recipe<'d>> {
        self.recipe
    }

    pub fn pin(&self) -> Option<BuilderPin> {
        self.pin
    }

    /// The passed account that the recipe resolved at `index` of the implementation's table.
    pub fn account(&self, index: intents_spec::Index<Accounts>) -> Result<AccountView> {
        Ok(*self.table.get(usize::from(index)).ok_or(RegistryError::WrongRecipeAccount)?)
    }

    pub fn signers(&self) -> &[PresentSigner] {
        &self.signers
    }

    /// The address of each signer input that the intent holds.
    pub fn signer_inputs(&self) -> &[SpecAddress] {
        &self.signer_inputs
    }
}

/// The exact versions that an intent names, and the range of the interface that the
/// implementation implements.
#[derive(Clone, Copy)]
pub struct DocumentIds<'d> {
    pub interface: &'d DocumentIdV1,
    pub implementation: &'d DocumentIdV1,
    pub implements: &'d DocumentIdV1,
}

impl<'d> DocumentIds<'d> {
    pub fn of(recipe: &'d Recipe<'_>) -> Self {
        let implementation = recipe.implementation();

        Self {
            interface: recipe.interface().id(),
            implementation: implementation.id(),
            implements: implementation.implements(),
        }
    }
}

/// The documents that `ids` names are approved, not paused, and old enough for `cutoff`, and the
/// interface version is the one that the implementation's range resolves to under `cutoff`.
/// Returns the builder pin of the implementation version.
fn check_passed_indexes(
    interface_index: &AccountView,
    implementation_index: &AccountView,
    ids: DocumentIds<'_>,
    cutoff: &ReleaseCutoff,
) -> Result<Option<BuilderPin>> {
    let interface_index = InterfaceIndex::load(*interface_index)?;
    let implementation_index = ImplementationIndex::load(*implementation_index)?;
    require!(implementation_index.interface == *interface_index.address(), RegistryError::WrongAccount);

    let interface = Index::of(&interface_index)?;
    let implementation = Index::of(&implementation_index)?;
    let implementation_id = ids.implementation;

    require_names(&interface, ids.interface)?;
    require_names(&implementation, implementation_id)?;
    require!(!interface.header.paused.get() && !implementation.header.paused.get(), RegistryError::DefinitionPaused);

    let entry = implementation.entry(&stored_version(&implementation_id.version));
    let approved = entry.filter(|entry| entry.approved.get() && interface.approves(implementation_index.address()));
    let approved = approved.ok_or(RegistryError::NotApproved)?;
    require!(cutoff.admits_version(approved.released_at.get()), RegistryError::VersionTooNew);

    // The text names the implementation version but not the interface version. So the interface
    // version must follow from the implementation and the index, or one text could name either.
    let resolved = interface.resolve_caret(&stored_version(&ids.implements.version), cutoff)?;
    let named = stored_version(&ids.interface.version);
    require!(compare_versions(&resolved.version, &named).is_eq(), RegistryError::InterfaceNotResolved);

    Ok(implementation.builder_pin(&stored_version(&implementation_id.version)))
}

fn require_names(index: &Index<'_>, id: &DocumentIdV1) -> Result<()> {
    require!(
        spec_address(&index.header.organization) == id.publisher && index.header.name_hash == id.name_hash,
        RegistryError::WrongAccount
    );

    Ok(())
}
