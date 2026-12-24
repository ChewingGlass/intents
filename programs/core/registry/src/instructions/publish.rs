use anchor_lang::accounts::{SlabInit, SlabSchema};
use anchor_lang::prelude::*;
use bytemuck::Pod;
use intents_builder::account::AddressOnly;
use intents_spec::values::message_coverage::unprinted_inputs;
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{check_minor_successor, template::unambiguous, Fits, Interface};

use crate::document::{Document, Unfitted, View};
use crate::error::RegistryError;
use crate::state::buffer::BufferAccount;
use crate::state::index::{self, Index, IndexAccount, InterfaceIndex, VersionEntryV1, VersionIndexV1};
use crate::state::organization::OrganizationV1;
use crate::state::tail::create_with_tail;
use crate::state::version::{version_id, CircuitV1, ImplementationV1, InterfaceV1, InterfaceVersion};
use crate::state::wire::{PodBool, PodU64, SemverV1};
use crate::state::{created, spec_address, stored_version, MaybeCreated, INDEX_SEED};

/// Publishes the document in `buffer` as a new version of `index`, and closes the buffer. The head
/// does not move. `interface_index` and `interface_version` are the interface's index and the
/// version that the implementation implements, when `index` is an implementation's. The address of
/// the index and of each version account derives from a document, so the handler checks it.
#[derive(Accounts)]
pub struct Publish {
    #[account(mut)]
    pub payer: Signer,
    #[account(constraint = may_publish(&organization, &index, authority.address())? @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    pub organization: Account<OrganizationV1>,
    /// The document's index. The first version creates it.
    #[account(mut)]
    pub index: MaybeCreated<IndexAccount>,
    #[account(mut, close = buffer_writer)]
    pub buffer: BufferAccount,
    /// Receives the rent of the buffer.
    #[account(mut, address = buffer.authority @ RegistryError::WrongBuffer)]
    pub buffer_writer: AddressOnly,
    /// Created here, at the address that the document derives. A create refuses an existing account.
    #[account(mut)]
    pub version: AddressOnly,
    pub interface_index: Option<InterfaceIndex>,
    /// An account that no program created belongs to a version that nobody published.
    pub interface_version: Option<MaybeCreated<InterfaceVersion>>,
    pub system_program: Program<System>,
    /// For an interface, the version accounts of its versions on each side of the new one in its
    /// major. The handler derives their addresses from the index.
    pub lower_version: Option<InterfaceVersion>,
    pub higher_version: Option<InterfaceVersion>,
}

/// The index that the document's kind and id derive, and the version that `publish` adds to it.
struct Target {
    kind: DocumentKind,
    name_hash: [u8; 32],
    bump: u8,
    version: SemverV1,
}

/// The tier of an implementation version, and whether the interface's policy approves it.
#[derive(Default)]
struct Approval {
    approved: bool,
    tier: u8,
}

/// A document after the checks of its kind. An implementation's checks return its witness.
enum Checked<'a> {
    Interface,
    Implementation { fits: Fits<'a>, approval: Approval },
    Circuit,
}

pub fn publish(ctx: &mut Context<Publish>, document_hash: [u8; 32]) -> Result<()> {
    let accounts = &ctx.accounts;
    let bytes = accounts.buffer.as_slice();
    require!(anchor_lang::sha256(bytes) == document_hash, RegistryError::WrongDocumentHash);

    let document = Document::parse(bytes)?;
    let target = accounts.target(&document)?;
    let checked = match document.view {
        View::Interface(interface) => {
            accounts.check_neighbours(&target, &interface)?;
            Checked::Interface
        }
        View::Implementation(unfitted) => accounts.check_implementation(unfitted)?,
        View::Circuit => Checked::Circuit,
    };

    match created(&accounts.index)? {
        Some(index) => check_unpublished(&Index::of(&index)?, &target.version)?,
        None => accounts.create_index(&target)?,
    }

    let publish_slot = PodU64::from(Clock::get()?.slot);
    accounts.create_version(&target, publish_slot, bytes, &checked)?;

    let approval = match checked {
        Checked::Implementation { approval, .. } => approval,
        Checked::Interface | Checked::Circuit => Approval::default(),
    };

    let entry = VersionEntryV1 {
        version: target.version,
        publish_slot,
        approved: PodBool::from(approval.approved),
        removed: PodBool::from(false),
        tier: approval.tier,
    };

    index::insert_version(&mut IndexAccount::load_mut(*accounts.index)?, &accounts.payer, entry)
}

/// A version that the index lists, removed or not, cannot be published again.
fn check_unpublished(index: &Index<'_>, version: &SemverV1) -> Result<()> {
    let existing = index.entry(version);
    require!(!existing.is_some_and(|entry| entry.removed.get()), RegistryError::VersionRemoved);
    require!(existing.is_none(), RegistryError::AlreadyPublished);

    Ok(())
}

/// Refuses an interface version account that is not the one of `id`.
fn check_interface_version(id: &DocumentIdV1, passed: &InterfaceVersion) -> Result<()> {
    let seeds = intents_spec::version_seeds(DocumentKind::Interface, id).ok_or(RegistryError::WrongIndexKind)?;
    let (address, _) = anchor_lang::find_program_address(&seeds, &crate::ID);
    require!(address == *passed.address(), RegistryError::WrongAccount);

    Ok(())
}

fn published_interface(version: &InterfaceVersion) -> Result<Interface<'_>> {
    Interface::parse_published(version.as_slice()).map_err(|_| RegistryError::BadDocument.into())
}

/// The update authority publishes to an index. Only the organization authority creates one.
fn may_publish(
    organization: &Account<OrganizationV1>,
    index: &MaybeCreated<IndexAccount>,
    signer: &Address,
) -> Result<bool> {
    Ok(match created(index)? {
        Some(index) => organization.authorizes(&index.update_authority, signer),
        None => *signer == organization.authority,
    })
}

impl Publish {
    fn check_implementation<'a>(&self, unfitted: Unfitted<'a>) -> Result<Checked<'a>> {
        self.check_implements(unfitted.implements())?;
        let fits = self.check_fits_interface(unfitted)?;
        let implementation = fits.implementation();
        require!(*implementation.cluster() == crate::CLUSTER, RegistryError::WrongCluster);

        let tier = implementation.tier().map_err(|_| RegistryError::BadDocument)?;
        let approval = Approval { approved: self.policy_approves(tier)?, tier };

        Ok(Checked::Implementation { fits, approval })
    }

    /// The index at the address that the document's kind and id derive.
    fn target(&self, document: &Document<'_>) -> Result<Target> {
        let Document { kind, id, .. } = *document;
        require!(id.publisher == spec_address(self.organization.address()), RegistryError::WrongDocumentId);

        let kind_seed = [u8::from(kind)];
        let seeds: [&[u8]; 4] = [INDEX_SEED, &kind_seed, self.organization.address().as_ref(), &id.name_hash];
        let (address, bump) = anchor_lang::find_program_address(&seeds, &crate::ID);
        require!(address == *self.index.address(), RegistryError::WrongAccount);

        Ok(Target { kind, name_hash: id.name_hash, bump, version: stored_version(&id.version) })
    }

    /// Creates the index with the organization authority as its authorities. A later change names
    /// other authorities. An implementation's index links to the interface index that
    /// `check_implements` checked, and the link never changes.
    fn create_index(&self, target: &Target) -> Result<()> {
        let interface = match target.kind {
            DocumentKind::Implementation => {
                *self.interface_index.as_ref().ok_or(RegistryError::WrongAccount)?.address()
            }
            DocumentKind::Interface | DocumentKind::Circuit | DocumentKind::Intent => Address::default(),
        };
        let organization = *self.organization.address();
        let kind_seed = [u8::from(target.kind)];
        let bump = [target.bump];
        let seeds: [&[u8]; 5] = [INDEX_SEED, &kind_seed, organization.as_ref(), &target.name_hash, &bump];
        let new = VersionIndexV1::new(target.kind, organization, target.name_hash, Address::default());

        create_with_tail(&self.index, &self.payer, VersionIndexV1 { interface, ..new }, 0, &seeds)?;

        Ok(())
    }

    /// Implementations bind an interface's inputs and outputs by position across its major, so the
    /// new version must keep the layout of the version below it, and the version above it must keep
    /// the new one's.
    fn check_neighbours(&self, target: &Target, interface: &Interface<'_>) -> Result<()> {
        let Some(index) = created(&self.index)? else { return Ok(()) };
        let neighbours = Index::of(&index)?.neighbours(&target.version)?;
        let lower = self.neighbour(target, neighbours.lower, self.lower_version.as_ref())?;
        let higher = self.neighbour(target, neighbours.higher, self.higher_version.as_ref())?;

        if let Some(lower) = lower {
            check_minor_successor(&published_interface(lower)?, interface)
                .map_err(|_| RegistryError::IncompatibleVersion)?;
        }

        if let Some(higher) = higher {
            check_minor_successor(interface, &published_interface(higher)?)
                .map_err(|_| RegistryError::IncompatibleVersion)?;
        }

        Ok(())
    }

    /// The version account of `entry`, which must be the account at `passed`.
    fn neighbour<'a>(
        &self,
        target: &Target,
        entry: Option<&VersionEntryV1>,
        passed: Option<&'a InterfaceVersion>,
    ) -> Result<Option<&'a InterfaceVersion>> {
        let Some(entry) = entry else { return Ok(None) };
        let passed = passed.ok_or(RegistryError::WrongAccount)?;
        let id = version_id(self.organization.address(), &target.name_hash, &entry.version);
        check_interface_version(&id, passed)?;

        Ok(Some(passed))
    }

    /// Each value that the implementation names is one that the interface has. The message prints
    /// each input that can change the transaction, and no two intents print the same text. The
    /// interface is the lowest version of the implementation's range. A later minor keeps the
    /// position of each value of an earlier one, and verify refuses each input that it adds.
    fn check_fits_interface<'a>(&self, unfitted: Unfitted<'a>) -> Result<Fits<'a>> {
        let passed = self.interface_version.as_ref().ok_or(RegistryError::WrongAccount)?;
        let version = created(passed)?.ok_or(RegistryError::WrongAccount)?;
        check_interface_version(unfitted.implements(), &version)?;
        let interface = published_interface(&version)?;
        let fits = unfitted.fit(&interface)?;
        let implementation = fits.implementation();

        let bad = |_| RegistryError::BadDocument;
        let mut unprinted = unprinted_inputs(
            &interface,
            implementation.message().map_err(bad)?,
            implementation.applies_checks().map_err(bad)?,
        )
        .map_err(bad)?;
        require!(unprinted.next().is_none(), RegistryError::UnprintedInput);

        unambiguous::check_message(interface, implementation).map_err(|_| RegistryError::AmbiguousMessage)?;

        Ok(fits)
    }

    /// The interface index must list the lowest version of the range that the implementation names.
    /// An implementation's index stays linked to the interface index that its first version named.
    fn check_implements(&self, implements: &DocumentIdV1) -> Result<()> {
        let interface_index = self.interface_index.as_ref().ok_or(RegistryError::WrongAccount)?;

        if let Some(index) = created(&self.index)? {
            require!(index.interface == *interface_index.address(), RegistryError::WrongAccount);
        }

        let interface = Index::of(interface_index)?;

        require!(
            spec_address(&interface.header.organization) == implements.publisher
                && interface.header.name_hash == implements.name_hash,
            RegistryError::WrongDocumentId
        );

        let interface_version =
            interface.entry(&stored_version(&implements.version)).ok_or(RegistryError::InterfaceVersionNotPublished)?;
        require!(!interface_version.removed.get(), RegistryError::VersionRemoved);

        Ok(())
    }

    fn policy_approves(&self, tier: u8) -> Result<bool> {
        let interface_index = self.interface_index.as_ref().ok_or(RegistryError::WrongAccount)?;
        let Some(implementation) = created(&self.index)? else { return Ok(false) };

        Ok(Index::of(interface_index)?.policy_approves(self.index.address(), &Index::of(&implementation)?, tier))
    }

    fn create_version(
        &self,
        target: &Target,
        publish_slot: PodU64,
        document: &[u8],
        checked: &Checked<'_>,
    ) -> Result<()> {
        let id = version_id(self.organization.address(), &target.name_hash, &target.version);
        let address_seeds = intents_spec::version_seeds(target.kind, &id).ok_or(RegistryError::WrongIndexKind)?;

        let (address, bump) = anchor_lang::find_program_address(&address_seeds, &crate::ID);

        require!(address == *self.version.address(), RegistryError::WrongAccount);

        let [kind_seed, organization_seed, name_seed, major, minor, patch] = address_seeds;
        let signer_seeds: [&[u8]; 7] = [kind_seed, organization_seed, name_seed, major, minor, patch, &[bump]];
        let version = target.version;

        match checked {
            Checked::Interface => {
                let header = InterfaceV1 { version, publish_slot, reserved: 0 };
                self.write_version(header, document, &signer_seeds)
            }
            Checked::Implementation { fits, .. } => {
                let header = ImplementationV1 { version, publish_slot, implements_inputs: fits.implements_inputs() };
                self.write_version(header, document, &signer_seeds)
            }
            Checked::Circuit => {
                self.write_version(CircuitV1 { version, publish_slot, reserved: 0 }, document, &signer_seeds)
            }
        }
    }

    /// Each kind has its fixed part under its own discriminator.
    fn write_version<H: SlabInit + SlabSchema + Pod>(&self, header: H, document: &[u8], seeds: &[&[u8]]) -> Result<()> {
        create_with_tail::<H>(self.version.account(), &self.payer, header, document.len(), seeds)?
            .as_mut_slice()
            .copy_from_slice(document);

        Ok(())
    }
}
