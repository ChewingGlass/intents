use anchor_lang::prelude::*;
use sdp_intents_spec::message_coverage::unprinted_inputs;
use sdp_intents_spec::wire::{DocumentHeaderV1, DocumentIdV1, DocumentKind};
use sdp_intents_spec::{check_minor_successor, unambiguous, Circuit, Implementation, Interface};

use crate::error::RegistryError;
use crate::state::buffer::{BufferAccount, MAX_DOCUMENT_LEN};
use crate::state::index::{self, Index, IndexAccount, VersionEntryV1, VersionIndexV1};
use crate::state::organization::OrganizationV1;
use crate::state::version::{self, version_id, InterfaceV1};
use crate::state::wire::{PodBool, PodU64, SemverV1};
use crate::state::{spec_address, stored_version, write_fixed, ProgramHasher, INDEX_SEED};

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
    pub index: UncheckedAccount,
    #[account(mut, close = buffer_writer)]
    pub buffer: BufferAccount,
    /// Receives the rent of the buffer.
    #[account(mut, address = buffer.writer()? @ RegistryError::WrongBuffer)]
    pub buffer_writer: UncheckedAccount,
    #[account(mut)]
    pub version: UncheckedAccount,
    pub interface_index: Option<IndexAccount>,
    pub interface_version: Option<UncheckedAccount>,
    pub system_program: Program<System>,
    /// For an interface, the version accounts of its live versions on each side of the new one in
    /// its major. The handler derives their addresses from the index.
    pub lower_version: Option<UncheckedAccount>,
    pub higher_version: Option<UncheckedAccount>,
}

/// The index that the document's kind and id derive.
struct Target {
    kind: DocumentKind,
    name_hash: [u8; 32],
    bump: u8,
}

/// The version that `publish` adds, whether the interface's policy approves it, and its tier.
struct Published {
    target: Target,
    version: SemverV1,
    approved: bool,
    tier: u8,
}

impl Published {
    fn new(target: Target, id: &DocumentIdV1, approved: bool, tier: u8) -> Self {
        Self { target, version: stored_version(&id.version), approved, tier }
    }
}

pub fn publish(ctx: &mut Context<Publish>, document_hash: [u8; 32]) -> Result<()> {
    let accounts = &ctx.accounts;
    let document = accounts.buffer.document()?;

    require!(document.len() <= MAX_DOCUMENT_LEN, RegistryError::DocumentTooLarge);
    require!(anchor_lang::sha256(&document) == document_hash, RegistryError::WrongDocumentHash);

    let published = accounts.check_document(&document)?;
    let target = &published.target;

    match accounts.existing_index()? {
        Some(data) => {
            let existing = Index::parse(&data)?.entry(&published.version).copied();
            require!(!existing.is_some_and(|entry| entry.removed.get()), RegistryError::VersionRemoved);
            require!(existing.is_none(), RegistryError::AlreadyPublished);
        }
        None => accounts.create_index(target)?,
    }

    let publish_slot = Clock::get()?.slot;
    accounts.create_version(target, &published.version, publish_slot, &document)?;
    drop(document);

    let entry = VersionEntryV1 {
        version: published.version,
        publish_slot: PodU64::from(publish_slot),
        approved: PodBool::from(published.approved),
        removed: PodBool::from(false),
        tier: published.tier,
    };

    let mut index_view = *accounts.index.account();

    index::insert_version(&mut index_view, accounts.payer.account(), entry)
}

/// The tier that a flow states. A flow's real tier is the worst tier of its step implementations,
/// which other documents hold, so the registry stores the claim and the policy never approves a flow
/// on it: the approve authority approves each flow version.
fn declared_flow_tier(implementation: &Implementation<'_>) -> Result<u8> {
    let declared = implementation.declared_flow_tier().map_err(|_| RegistryError::BadDocument)?;

    Ok(declared.ok_or(RegistryError::BadDocument)?.claimed())
}

/// The data of the version account of `id`, which must be the account at `passed`.
fn version_account<'a>(
    kind: DocumentKind,
    id: &DocumentIdV1,
    passed: &'a UncheckedAccount,
) -> Result<pinocchio::account::Ref<'a, [u8]>> {
    let seeds = sdp_intents_spec::version_seeds(kind, id).ok_or(RegistryError::WrongIndexKind)?;
    let (address, _) = anchor_lang::find_program_address(&seeds, &crate::ID);
    require!(address == *passed.address(), RegistryError::WrongAccount);

    version::load(passed.account(), kind)
}

/// The update authority publishes to an index. Only the organization authority creates one.
fn may_publish(organization: &Account<OrganizationV1>, index: &UncheckedAccount, signer: &Address) -> Result<bool> {
    if !index.owned_by(&crate::ID) {
        return Ok(*signer == organization.authority);
    }

    let data = index::load(index.account())?;

    Ok(organization.authorizes(&Index::parse(&data)?.header.update_authority, signer))
}

/// The kind that the document's header states. The kind's own parse checks the rest.
fn document_kind(document: &[u8]) -> Result<DocumentKind> {
    let kind = document.get(core::mem::offset_of!(DocumentHeaderV1, kind)).ok_or(RegistryError::BadDocument)?;

    DocumentKind::try_from(*kind).map_err(|_| RegistryError::BadDocument.into())
}

impl Publish {
    /// Validates the document with its view and the limits, and checks that its id names the index.
    /// Every message prints the document's name, and every seed uses its hash, so the name must
    /// hash to the id's name hash.
    fn check_document(&self, document: &[u8]) -> Result<Published> {
        let kind = document_kind(document)?;

        match kind {
            DocumentKind::Interface => {
                let interface = Interface::parse_without_hints(document).map_err(|_| RegistryError::BadDocument)?;
                crate::limits::check_interface(&interface)?;
                interface.bound_name::<ProgramHasher>().map_err(|_| RegistryError::WrongNameHash)?;
                let target = self.target(kind, interface.id())?;
                self.check_neighbours(&target, &interface)?;

                Ok(Published::new(target, interface.id(), false, 0))
            }
            DocumentKind::Implementation => {
                let implementation =
                    Implementation::parse_without_hints(document).map_err(|_| RegistryError::BadDocument)?;
                crate::limits::check_implementation(&implementation)?;
                implementation.bind_names::<ProgramHasher>().map_err(|_| RegistryError::WrongNameHash)?;
                require!(*implementation.cluster() == crate::CLUSTER, RegistryError::WrongCluster);
                let target = self.target(kind, implementation.id())?;
                self.check_implements(&implementation)?;
                self.check_message(&implementation)?;
                let fixed_tier = implementation.fixed_tier().map_err(|_| RegistryError::BadDocument)?;
                let approved = self.policy_approves(fixed_tier)?;
                let tier = match fixed_tier {
                    Some(tier) => tier,
                    None => declared_flow_tier(&implementation)?,
                };

                Ok(Published::new(target, implementation.id(), approved, tier))
            }
            DocumentKind::Circuit => {
                let circuit = Circuit::parse(document).map_err(|_| RegistryError::BadDocument)?;
                crate::limits::check_circuit(&circuit)?;
                circuit.bound_name::<ProgramHasher>().map_err(|_| RegistryError::WrongNameHash)?;
                let target = self.target(kind, circuit.id())?;

                Ok(Published::new(target, circuit.id(), false, 0))
            }
            DocumentKind::Intent => Err(RegistryError::WrongIndexKind.into()),
        }
    }

    /// The index at the address that `kind` and the document's id derive.
    fn target(&self, kind: DocumentKind, id: &DocumentIdV1) -> Result<Target> {
        require!(id.publisher == spec_address(self.organization.address()), RegistryError::WrongDocumentId);

        let kind_seed = [u8::from(kind)];
        let seeds: [&[u8]; 4] = [INDEX_SEED, &kind_seed, self.organization.address().as_ref(), &id.name_hash];
        let (address, bump) = anchor_lang::find_program_address(&seeds, &crate::ID);
        require!(address == *self.index.address(), RegistryError::WrongAccount);

        Ok(Target { kind, name_hash: id.name_hash, bump })
    }

    /// The data of the index, or `None` before the first version creates it.
    fn existing_index(&self) -> Result<Option<pinocchio::account::Ref<'_, [u8]>>> {
        match self.index.owned_by(&crate::ID) {
            true => index::load(self.index.account()).map(Some),
            false => Ok(None),
        }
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
        anchor_lang::create_account_signed(
            self.payer.account(),
            self.index.account(),
            index::FIXED_LEN,
            &crate::ID,
            &seeds,
        )?;

        let new = VersionIndexV1::new(target.kind, organization, target.name_hash, Address::default());
        let header = VersionIndexV1 { interface, ..new };
        let mut view = *self.index.account();
        let mut data = view.try_borrow_mut()?;

        write_fixed(&mut data, VersionIndexV1::DISCRIMINATOR, &header)
    }

    /// Implementations bind an interface's inputs and outputs by position across its major, so the
    /// new version must keep the layout of the version below it, and the version above it must keep
    /// the new one's.
    fn check_neighbours(&self, target: &Target, interface: &Interface<'_>) -> Result<()> {
        let Some(data) = self.existing_index()? else { return Ok(()) };
        let neighbours = Index::parse(&data)?.neighbours(&stored_version(&interface.id().version));
        let lower = self.neighbour(target, neighbours.lower, self.lower_version.as_ref())?;
        let higher = self.neighbour(target, neighbours.higher, self.higher_version.as_ref())?;

        if let Some(lower) = lower {
            let lower =
                Interface::parse_published(version::document(&lower)?).map_err(|_| RegistryError::BadDocument)?;
            check_minor_successor(&lower, interface).map_err(|_| RegistryError::IncompatibleVersion)?;
        }

        if let Some(higher) = higher {
            let higher =
                Interface::parse_published(version::document(&higher)?).map_err(|_| RegistryError::BadDocument)?;
            check_minor_successor(interface, &higher).map_err(|_| RegistryError::IncompatibleVersion)?;
        }

        Ok(())
    }

    /// The data of the version account of `entry`, which must be the account at `passed`.
    fn neighbour<'a>(
        &self,
        target: &Target,
        entry: Option<&VersionEntryV1>,
        passed: Option<&'a UncheckedAccount>,
    ) -> Result<Option<pinocchio::account::Ref<'a, [u8]>>> {
        let Some(entry) = entry else { return Ok(None) };
        let passed = passed.ok_or(RegistryError::WrongAccount)?;
        let id = version_id(self.organization.address(), &target.name_hash, &entry.version);

        version_account(target.kind, &id, passed).map(Some)
    }

    /// The message prints each input that can change the transaction, and no two intents print the
    /// same text. The interface is the lowest version of the implementation's range. A later minor
    /// keeps each input of an earlier one at its position, so the message prints the same there.
    fn check_message(&self, implementation: &Implementation<'_>) -> Result<()> {
        let passed = self.interface_version.as_ref().ok_or(RegistryError::WrongAccount)?;
        let data = version_account(DocumentKind::Interface, implementation.implements(), passed)?;
        let interface =
            Interface::parse_published(version::document(&data)?).map_err(|_| RegistryError::BadDocument)?;

        let bad = |_| RegistryError::BadDocument;
        let mut unprinted = unprinted_inputs(
            &interface,
            implementation.recipe().map_err(bad)?,
            implementation.message().map_err(bad)?,
            implementation.applies().map_err(bad)?,
        )
        .map_err(bad)?;
        require!(unprinted.next().is_none(), RegistryError::UnprintedInput);

        unambiguous::check_message(interface, *implementation).map_err(|_| RegistryError::AmbiguousMessage.into())
    }

    /// The interface index must list the lowest version of the range that the implementation names.
    /// An implementation's index stays linked to the interface index that its first version named.
    fn check_implements(&self, implementation: &Implementation<'_>) -> Result<()> {
        let interface_index = self.interface_index.as_ref().ok_or(RegistryError::WrongAccount)?;

        if let Some(data) = self.existing_index()? {
            require!(Index::parse(&data)?.header.interface == *interface_index.address(), RegistryError::WrongAccount);
        }

        let data = interface_index.data()?;
        let interface = Index::parse(&data)?;
        let implements = implementation.implements();
        interface.require_kind(DocumentKind::Interface)?;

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

    fn policy_approves(&self, tier: Option<u8>) -> Result<bool> {
        let interface_index = self.interface_index.as_ref().ok_or(RegistryError::WrongAccount)?;
        let interface = interface_index.data()?;
        let Some(implementation) = self.existing_index()? else { return Ok(false) };

        Ok(Index::parse(&interface)?.policy_approves(self.index.address(), &Index::parse(&implementation)?, tier))
    }

    fn create_version(&self, target: &Target, version: &SemverV1, publish_slot: u64, document: &[u8]) -> Result<()> {
        let id = version_id(self.organization.address(), &target.name_hash, version);
        let address_seeds = sdp_intents_spec::version_seeds(target.kind, &id).ok_or(RegistryError::WrongIndexKind)?;

        let (address, bump) = anchor_lang::find_program_address(&address_seeds, &crate::ID);

        require!(address == *self.version.address(), RegistryError::WrongAccount);

        let [kind_seed, organization_seed, name_seed, major, minor, patch] = address_seeds;
        let signer_seeds: [&[u8]; 7] = [kind_seed, organization_seed, name_seed, major, minor, patch, &[bump]];
        let space = version::FIXED_LEN.checked_add(document.len()).ok_or(ProgramError::ArithmeticOverflow)?;
        anchor_lang::create_account_signed(
            self.payer.account(),
            self.version.account(),
            space,
            &crate::ID,
            &signer_seeds,
        )?;

        // Every kind shares the layout of `InterfaceV1`. The discriminator names the kind.
        let header = InterfaceV1 { version: *version, publish_slot: PodU64::from(publish_slot) };
        let discriminator = version::discriminator(target.kind)?;
        let mut view = *self.version.account();
        let mut data = view.try_borrow_mut()?;

        write_fixed(&mut data, discriminator, &header)?;
        data.get_mut(version::FIXED_LEN..).ok_or(RegistryError::WrongAccount)?.copy_from_slice(document);

        Ok(())
    }
}
