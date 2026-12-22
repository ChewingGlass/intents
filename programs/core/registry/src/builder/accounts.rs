//! The registry's accounts as a builder reads them: the address that each id derives, and views of
//! the organization and the index at those addresses. The planner passes an empty account where none
//! exists, so an account that the registry does not own reads as absent.

use crate::state::index::{Index, VersionIndexV1};
use crate::state::organization::OrganizationV1;
use crate::state::version::version_id;
use crate::state::wire::SemverV1;
use crate::state::{owned_data, INDEX_SEED, ORGANIZATION_SEED};
use anchor_lang::prelude::{Address, ProgramError};
use anchor_lang::{wincode, AnchorSerialize, Discriminator, BORSH_CONFIG};
use intents_builder::{Build, Meta};
use intents_spec::account_fixed;
use intents_spec::wire::DocumentKind;
use pinocchio::account::{AccountView, Ref};

use crate::builder::document_id::DocumentId;
use crate::builder::refusal::{Refusal, Stop};

pub const REGISTRY: Address = crate::ID;

/// The kinds of document that an organization can hold under one name.
const KINDS: [DocumentKind; 3] = [DocumentKind::Interface, DocumentKind::Implementation, DocumentKind::Circuit];

pub fn organization_address(build: &mut Build<'_>, name: &[u8]) -> Result<Address, Stop> {
    Ok(build.program_address(&[ORGANIZATION_SEED, &anchor_lang::sha256(name)], &REGISTRY)?)
}

pub fn index_address(
    build: &mut Build<'_>,
    kind: DocumentKind,
    organization: &Address,
    name_hash: &[u8; 32],
) -> Result<Address, Stop> {
    Ok(build.program_address(&[INDEX_SEED, &[u8::from(kind)], organization.as_ref(), name_hash], &REGISTRY)?)
}

pub fn version_address(
    build: &mut Build<'_>,
    kind: DocumentKind,
    organization: &Address,
    name_hash: &[u8; 32],
    version: &SemverV1,
) -> Result<Address, Stop> {
    let id = version_id(organization, name_hash, version);
    let seeds = intents_spec::version_seeds(kind, &id).ok_or(Refusal::WrongKind)?;

    Ok(build.program_address(&seeds, &REGISTRY)?)
}

/// Adds a registry instruction. Its data comes from the registry's own argument type, so a change
/// to the arguments fails this builder's compile.
pub fn push_instruction<I: Discriminator + AnchorSerialize>(
    build: &mut Build<'_>,
    accounts: &[Meta],
    instruction: &I,
) -> Result<(), Stop> {
    let arguments = wincode::config::serialize(instruction, BORSH_CONFIG).map_err(|_| ProgramError::BorshIoError)?;
    let data = [I::DISCRIMINATOR, &arguments].concat();

    Ok(build.instruction(&REGISTRY, accounts, &data)?)
}

/// An optional account of an Anchor instruction. The program's own address stands for an absent one.
pub fn optional(address: Option<Address>, meta: fn(&Address) -> Meta) -> Meta {
    address.as_ref().map_or_else(|| Meta::readonly(&REGISTRY), meta)
}

pub struct Organization<'a> {
    pub view: &'a AccountView,
    data: Ref<'a, [u8]>,
}

impl<'a> Organization<'a> {
    pub fn read(view: &'a AccountView) -> Result<Self, Stop> {
        let data = owned_data(view, OrganizationV1::DISCRIMINATOR).map_err(|_| Refusal::NoOrganization)?;
        let organization = Self { view, data };
        organization.fixed()?;

        Ok(organization)
    }

    pub fn address(&self) -> &'a Address {
        self.view.address()
    }

    pub fn authority(&self) -> Result<Address, Stop> {
        Ok(self.fixed()?.authority)
    }

    pub fn name(&self) -> Result<&[u8], Stop> {
        Ok(self.fixed()?.name().ok_or(Refusal::NoOrganization)?)
    }

    fn fixed(&self) -> Result<&OrganizationV1, Stop> {
        Ok(account_fixed(&self.data).ok_or(Refusal::NoOrganization)?)
    }
}

pub struct IndexAccount<'a> {
    pub view: &'a AccountView,
    data: Ref<'a, [u8]>,
}

impl<'a> IndexAccount<'a> {
    /// `None` when no index is at the address.
    pub fn read(view: &'a AccountView) -> Option<Self> {
        let data = owned_data(view, VersionIndexV1::DISCRIMINATOR).ok()?;
        Index::parse(&data).ok()?;

        Some(Self { view, data })
    }

    pub fn address(&self) -> &'a Address {
        self.view.address()
    }

    pub fn index(&self) -> Result<Index<'_>, Stop> {
        Index::parse(&self.data).map_err(|_| Refusal::NoDocument.into())
    }

    /// The accounts of `update_approvals` on this index of `organization`.
    pub fn update_approvals(&self, authority: &Address, organization: &Address) -> [Meta; 3] {
        [Meta::signer(authority), Meta::readonly(organization), Meta::writable(self.address())]
    }
}

/// The one index that an organization holds under a name, whatever its kind.
pub struct Located<'a> {
    pub kind: DocumentKind,
    pub organization: Organization<'a>,
    pub index: IndexAccount<'a>,
}

impl<'a> Located<'a> {
    /// An organization can hold an interface and an implementation of one name, and the id cannot
    /// say which, so that name is refused.
    pub fn find(build: &mut Build<'a>, id: &DocumentId<'_>) -> Result<Self, Stop> {
        let organization = organization_address(build, id.organization)?;
        let name_hash = id.name_hash();
        let [interface, implementation, circuit] =
            KINDS.map(|kind| index_address(build, kind, &organization, &name_hash));
        let views = build.require_accounts(&[organization, interface?, implementation?, circuit?])?;
        let [organization, indexes @ ..] = views else { return Err(Refusal::NoOrganization.into()) };
        let mut found = KINDS
            .into_iter()
            .zip(indexes)
            .filter_map(|(kind, view)| IndexAccount::read(view).map(|index| (kind, index)));

        match (found.next(), found.next()) {
            (Some((kind, index)), None) => Ok(Self { kind, organization: Organization::read(organization)?, index }),
            (None, _) => Err(Refusal::NoDocument.into()),
            (Some(_), Some(_)) => Err(Refusal::AmbiguousName.into()),
        }
    }

    /// The accounts of `update_index` on the located index.
    pub fn update_index(&self, authority: &Address, replacement: Option<Address>) -> [Meta; 4] {
        [
            Meta::signer(authority),
            Meta::readonly(self.organization.address()),
            Meta::writable(self.index.address()),
            optional(replacement, Meta::readonly),
        ]
    }

    /// The accounts of `remove` of the located index's `version` account. The rent goes to the
    /// authority.
    pub fn remove(&self, authority: &Address, version: Address) -> [Meta; 5] {
        [
            Meta::signer(authority),
            Meta::readonly(self.organization.address()),
            Meta::writable(self.index.address()),
            Meta::writable(&version),
            Meta::writable(authority),
        ]
    }

    /// The accounts of `set_definition_paused` on the located index.
    pub fn set_definition_paused(&self, config: &Address, pause_authority: &Address) -> [Meta; 3] {
        [Meta::readonly(config), Meta::signer(pause_authority), Meta::writable(self.index.address())]
    }
}
