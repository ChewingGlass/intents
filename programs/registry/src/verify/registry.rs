//! The registry part of `begin_intent`: the indexes name the documents, neither is paused, and the
//! implementation version is approved. No intent can waive the approval. [`check_passed_indexes`]
//! also checks the kinds of the indexes and the interface of the implementation index, which the
//! begin calls' account constraints check too. Every intent that a check uses passes its two
//! indexes here: its own, a flow's and each step's, each stated
//! intent's and each witness's. So one paused flag stops each of them.
//!
//! The engine's `bind` checks that the documents are the ones that the intent names. A version
//! account that the registry owns holds the document of the id in it, because `publish` creates
//! it only at the address of that id. So no address needs to be derived here.

use anchor_lang::prelude::*;
use anchor_lang::AnchorAccount;
use pinocchio::account::Ref;
use sdp_intents_engine::{Payers, Recipe};
use sdp_intents_spec::builder_pin::BuilderPin;
use sdp_intents_spec::wire::{DocumentIdV1, DocumentKind};

use crate::error::RegistryError;
use crate::state::index::{Index, IndexAccount};
use crate::state::{compare_versions, spec_address, stored_version, version};
use crate::verify::refused;

/// The two version accounts of an intent, borrowed in place, and its two indexes. `begin_intent`,
/// `begin_inner_intent` and each witness load their own intent here. A stated intent and a flow
/// find their accounts in other ways, so they do not.
pub struct ApprovedVersions<'v> {
    indexes: [&'v AccountView; 2],
    interface: Ref<'v, [u8]>,
    implementation: Ref<'v, [u8]>,
}

pub struct ApprovedRecipe<'a> {
    pub recipe: Recipe<'a>,
    pub pin: Option<BuilderPin>,
}

/// The bumps that the caller states: the implementation's program addresses, then the builder's.
#[derive(Clone, Copy)]
pub struct StatedBumps<'b> {
    pub implementation: &'b [u8],
    pub builder: &'b [u8],
}

impl<'v> ApprovedVersions<'v> {
    /// `fixed` is the interface index, the implementation index, the interface version, then the
    /// implementation version.
    pub fn load(fixed: [&'v AccountView; 4]) -> Result<Self> {
        let [interface_index, implementation_index, interface, implementation] = fixed;

        Ok(Self {
            indexes: [interface_index, implementation_index],
            interface: version::load(interface, DocumentKind::Interface)?,
            implementation: version::load(implementation, DocumentKind::Implementation)?,
        })
    }

    /// The recipe of `intent` with the stated bumps, once the indexes approve it.
    pub fn recipe<'d>(
        &'d self,
        intent: &'d [u8],
        payers: Payers<'d>,
        bumps: StatedBumps<'_>,
    ) -> Result<ApprovedRecipe<'d>> {
        let interface = version::document(&self.interface)?;
        let implementation = version::document(&self.implementation)?;
        let mut recipe = Recipe::parse_published(interface, implementation, intent, payers).map_err(refused)?;
        recipe.state_bumps(bumps.implementation).map_err(refused)?;
        recipe.state_builder_bumps(bumps.builder).map_err(refused)?;

        let [interface_index, implementation_index] = self.indexes;
        let pin = check_passed_indexes(interface_index, implementation_index, DocumentIds::of(&recipe))?;

        Ok(ApprovedRecipe { recipe, pin })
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

fn check_indexes(
    interface_index: &IndexAccount,
    implementation_index: &IndexAccount,
    ids: DocumentIds<'_>,
) -> Result<Option<BuilderPin>> {
    let interface_data = interface_index.data()?;
    let interface = Index::parse(&interface_data)?;
    let implementation_data = implementation_index.data()?;
    let implementation = Index::parse(&implementation_data)?;
    let implementation_id = ids.implementation;

    require_names(&interface, ids.interface)?;
    require_names(&implementation, implementation_id)?;
    require!(!interface.header.paused.get() && !implementation.header.paused.get(), RegistryError::DefinitionPaused);

    let version_approved =
        implementation.entry(&stored_version(&implementation_id.version)).is_some_and(|entry| entry.approved.get());
    require!(version_approved && interface.approves(implementation_index.address()), RegistryError::NotApproved);

    // The text names the implementation version but not the interface version. So the interface
    // version must follow from the implementation and the index, or one text could name either.
    let resolved = interface.resolve_caret(&stored_version(&ids.implements.version));
    let named = stored_version(&ids.interface.version);
    require!(
        resolved.is_some_and(|entry| compare_versions(&entry.version, &named).is_eq()),
        RegistryError::InterfaceNotResolved
    );

    Ok(implementation.builder_pin(&stored_version(&implementation_id.version)))
}

/// `check_indexes` for indexes that no account constraint needs to have checked.
pub fn check_passed_indexes(
    interface_index: &AccountView,
    implementation_index: &AccountView,
    ids: DocumentIds<'_>,
) -> Result<Option<BuilderPin>> {
    let interface_index = IndexAccount::load(*interface_index)?;
    let implementation_index = IndexAccount::load(*implementation_index)?;

    require!(
        interface_index.kind()? == DocumentKind::Interface
            && implementation_index.kind()? == DocumentKind::Implementation,
        RegistryError::WrongIndexKind
    );
    require!(implementation_index.header()?.interface == *interface_index.address(), RegistryError::WrongAccount);

    check_indexes(&interface_index, &implementation_index, ids)
}

fn require_names(index: &Index<'_>, id: &DocumentIdV1) -> Result<()> {
    require!(
        spec_address(&index.header.organization) == id.publisher && index.header.name_hash == id.name_hash,
        RegistryError::WrongAccount
    );

    Ok(())
}
