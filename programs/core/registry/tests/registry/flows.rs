//! The registry's instructions: organizations, indexes, buffers, versions, the head, removal, and
//! approvals, with the authority defaults and the signers that each one refuses.

use anchor_lang::prelude::ProgramError;
use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_program_testing::definitions;
use intents_spec::wire::DocumentKind;
use registry::state::organization::OrganizationV1;
use registry::state::semver;
use registry::RegistryError;

use crate::client::{self, version, IndexChange, Removal};
use crate::fixture::{read_index, write_buffer, DocumentTarget, Organization};
use crate::intents::{catalog, report};
use crate::svm::{
    failure, funded, lamports, pause_admin, pause_authority, registry_admin, send, svm, unconfigured_svm, Failure, SOL,
};

pub(crate) const INTERFACE: &str = "token.transfer";
pub(crate) const IMPLEMENTATION: &str = "system.token.transfer";

pub(crate) fn interface_document(organization: &Organization, version: &str) -> Result<Vec<u8>, Failure> {
    let text = definitions::TOKEN_TRANSFER.replace(r#""version": "1.1.0""#, &format!(r#""version": "{version}""#));

    Ok(catalog(organization).compile_interface(&text).map_err(report)?.bytes.clone())
}

/// The definitions implement the interface's current version. These tests publish the interface at
/// 1.0.0 first, so the implementation implements every 1.x.
fn first_interface(implementation: &str) -> String {
    implementation.replace("solana.org/token.transfer@^1.1", "solana.org/token.transfer@^1")
}

pub(crate) fn implementation_document(organization: &Organization, version: &str) -> Result<Vec<u8>, Failure> {
    let text = first_interface(definitions::SYSTEM_TRANSFER)
        .replace(r#""version": "1.0.3""#, &format!(r#""version": "{version}""#));
    let mut catalog = catalog(organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;

    Ok(catalog.compile_implementation(&text).map_err(report)?.bytes.clone())
}

fn index_data(svm: &LiteSVM, index: &Address) -> Result<Vec<u8>, Failure> {
    svm.get_account(index).map(|account| account.data).ok_or_else(|| failure("the index does not exist".into()))
}

#[test]
fn creates_an_organization_once() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let data = svm.get_account(&organization.address).unwrap().data;
    let stored: &OrganizationV1 = bytemuck::from_bytes(&data[8..]);

    assert_eq!(stored.authority, organization.authority.pubkey());
    assert_eq!(&stored.name[..usize::from(stored.name_len)], b"solana.org");

    let admin = registry_admin();
    let again = client::create_organization(&admin.pubkey(), &admin.pubkey(), "solana.org", &admin.pubkey());
    assert!(send(&mut svm, &[again], &[&admin]).is_err());

    let bad_name = client::create_organization(&admin.pubkey(), &admin.pubkey(), "solana org", &admin.pubkey());
    assert!(send(&mut svm, &[bad_name], &[&admin]).unwrap_err().is(RegistryError::BadName));

    let mut wrong_hash = client::create_organization(&admin.pubkey(), &admin.pubkey(), "jup.ag", &admin.pubkey());
    let hash = client::name_hash("jup.ag");
    let name_at = wrong_hash.data.windows(32).position(|window| window == hash).unwrap() + 32 + 4;
    wrong_hash.data[name_at] = b'k';
    assert!(send(&mut svm, &[wrong_hash], &[&admin]).unwrap_err().is(RegistryError::WrongNameHash));
}

#[test]
fn only_the_admin_creates_an_organization_while_the_registry_gates_them() {
    let mut svm = svm().unwrap();
    let squatter = funded(&mut svm, SOL).unwrap();
    let owner = Address::new_unique();

    let taken = client::create_organization(&squatter.pubkey(), &squatter.pubkey(), "solana", &squatter.pubkey());
    assert!(send(&mut svm, &[taken], &[&squatter]).unwrap_err().is(RegistryError::OrganizationsGated));

    let admin = registry_admin();
    let given = client::create_organization(&squatter.pubkey(), &admin.pubkey(), "solana", &owner);
    send(&mut svm, &[given], &[&squatter, &admin]).unwrap();

    let data = svm.get_account(&client::organization_address("solana")).unwrap().data;
    let stored: &OrganizationV1 = bytemuck::from_bytes(&data[8..]);
    assert_eq!(stored.authority, owner);
}

#[test]
fn anyone_creates_an_organization_once_the_admin_opens_the_registry() {
    let mut svm = svm().unwrap();
    let admin = registry_admin();
    let anyone = funded(&mut svm, SOL).unwrap();

    let stranger_opens = client::set_organizations_gated(&anyone.pubkey(), false);
    assert!(send(&mut svm, &[stranger_opens], &[&anyone]).unwrap_err().is(RegistryError::WrongAuthority));

    send(&mut svm, &[client::set_organizations_gated(&admin.pubkey(), false)], &[&admin]).unwrap();
    let created = client::create_organization(&anyone.pubkey(), &anyone.pubkey(), "jup.ag", &anyone.pubkey());
    send(&mut svm, &[created], &[&anyone]).unwrap();

    send(&mut svm, &[client::set_organizations_gated(&admin.pubkey(), true)], &[&admin]).unwrap();
    let gated = client::create_organization(&anyone.pubkey(), &anyone.pubkey(), "kamino", &anyone.pubkey());
    assert!(send(&mut svm, &[gated], &[&anyone]).unwrap_err().is(RegistryError::OrganizationsGated));
}

#[test]
fn the_admin_moves_to_a_new_key() {
    let mut svm = svm().unwrap();
    let admin = registry_admin();
    let successor = funded(&mut svm, SOL).unwrap();

    send(&mut svm, &[client::set_registry_admin(&admin.pubkey(), &successor.pubkey())], &[&admin]).unwrap();

    let old = client::create_organization(&admin.pubkey(), &admin.pubkey(), "solana", &admin.pubkey());
    assert!(send(&mut svm, &[old], &[&admin]).unwrap_err().is(RegistryError::OrganizationsGated));

    let new = client::create_organization(&successor.pubkey(), &successor.pubkey(), "solana", &successor.pubkey());
    send(&mut svm, &[new], &[&successor]).unwrap();
}

#[test]
fn set_config_keeps_both_pause_roles() {
    let mut svm = svm().unwrap();
    let admin = registry_admin();

    let taken = client::set_definition_pause_authority(&admin.pubkey(), &admin.pubkey());
    assert!(send(&mut svm, &[taken], &[&admin]).unwrap_err().is(RegistryError::NotPauseAdmin));

    let changes = [
        client::set_registry_admin(&admin.pubkey(), &admin.pubkey()),
        client::set_organizations_gated(&admin.pubkey(), false),
    ];
    send(&mut svm, &changes, &[&admin]).unwrap();
    let config = svm.get_account(&client::config_address()).unwrap().data;
    let config = intents_registry_client::ConfigView::parse(&config).unwrap();
    assert_eq!(config.pause_authority().0, pause_authority().pubkey().to_bytes());
    assert_eq!(config.pause_admin().0, pause_admin().pubkey().to_bytes());
    assert!(!config.organizations_gated());
}

#[test]
fn only_the_upgrade_authority_creates_the_config_once() {
    let mut svm = unconfigured_svm().unwrap();
    let stranger = funded(&mut svm, SOL).unwrap();

    let organization =
        client::create_organization(&stranger.pubkey(), &stranger.pubkey(), "solana", &stranger.pubkey());
    assert!(send(&mut svm, &[organization], &[&stranger]).is_err(), "no organization exists before the config");

    let address = stranger.pubkey();
    let taken = client::initialize_config(&address, &address, &address, &address, &address);
    assert!(send(&mut svm, &[taken], &[&stranger]).unwrap_err().is(RegistryError::NotUpgradeAuthority));

    let admin = registry_admin();
    svm.airdrop(&admin.pubkey(), SOL).unwrap();
    let pauser = pause_authority().pubkey();
    let upgrade = admin.pubkey();
    let pause_admin = pause_admin().pubkey();
    let initialize = client::initialize_config(&upgrade, &upgrade, &upgrade, &pauser, &pause_admin);
    send(&mut svm, &[initialize], &[&admin]).unwrap();

    let again = client::initialize_config(&upgrade, &upgrade, &address, &address, &address);
    assert!(send(&mut svm, &[again], &[&admin]).is_err(), "the config is created once");
    let stored = svm.get_account(&client::config_address()).unwrap().data;
    let config = intents_registry_client::ConfigView::parse(&stored).unwrap();
    assert_eq!(config.admin().0, upgrade.to_bytes());
    assert_eq!(config.pause_authority().0, pauser.to_bytes());
    assert_eq!(config.pause_admin().0, pause_admin.to_bytes());
}

#[test]
fn only_the_organization_authority_changes_it() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let stranger = funded(&mut svm, SOL).unwrap();

    let taken = client::set_organization_authority(&organization.address, &stranger.pubkey(), &stranger.pubkey());
    assert!(send(&mut svm, &[taken], &[&stranger]).unwrap_err().is(RegistryError::WrongAuthority));

    let given =
        client::set_organization_authority(&organization.address, &organization.authority.pubkey(), &stranger.pubkey());
    send(&mut svm, &[given], &[&organization.authority]).unwrap();

    let data = svm.get_account(&organization.address).unwrap().data;
    assert_eq!(bytemuck::from_bytes::<OrganizationV1>(&data[8..]).authority, stranger.pubkey());
}

#[test]
fn publishes_versions_in_order_and_never_moves_the_head() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let index = organization.index(DocumentKind::Interface, INTERFACE);
    let newer = interface_document(&organization, "1.1.0").unwrap();
    let older = interface_document(&organization, "1.0.0").unwrap();

    let newer_version = organization.publish(&mut svm, INTERFACE, &newer, None).unwrap();
    organization.publish(&mut svm, INTERFACE, &older, None).unwrap();

    let data = index_data(&svm, &index).unwrap();
    let parsed = read_index(&data).unwrap();
    let versions: Vec<_> = parsed.versions.iter().map(|entry| client::version_from_account(entry.version)).collect();
    assert_eq!(versions, [version(1, 0, 0), version(1, 1, 0)]);
    assert!(!parsed.header.has_head.get());
    assert_eq!(&svm.get_account(&newer_version).unwrap().data[intents_spec::VERSION_HEADER_LEN..], newer.as_slice());

    let republished = organization.publish(&mut svm, INTERFACE, &older, None).unwrap_err();
    assert!(republished.is(RegistryError::AlreadyPublished), "{republished}");

    let change = IndexChange { authority: organization.authority.pubkey(), organization: organization.address, index };
    send(&mut svm, &[change.set_head(&version(1, 1, 0))], &[&organization.authority]).unwrap();
    let missing = send(&mut svm, &[change.set_head(&version(2, 0, 0))], &[&organization.authority]).unwrap_err();
    assert!(missing.is(RegistryError::VersionNotPublished));

    let data = index_data(&svm, &index).unwrap();
    let parsed = read_index(&data).unwrap();
    assert!(parsed.header.has_head.get() && parsed.header.head == semver(1, 1, 0));
}

#[test]
fn publish_refuses_a_wrong_hash_a_wrong_signer_and_another_name() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let index = organization.index(DocumentKind::Interface, INTERFACE);
    let document = interface_document(&organization, "1.0.0").unwrap();
    let authority = organization.authority.pubkey();

    let buffer = write_buffer(&mut svm, &organization.authority, &document).unwrap();
    let publication = client::Publication {
        payer: authority,
        authority,
        organization: organization.address,
        index,
        buffer,
        buffer_writer: authority,
        version: client::version_address(DocumentKind::Interface, &organization.address, INTERFACE, &version(1, 0, 0))
            .unwrap(),
        interface_index: None,
        interface_version: None,
        lower_version: None,
        higher_version: None,
    };
    let wrong_hash = send(
        &mut svm,
        &[client::publish(&publication, [7; 32], registry::PublishedKind::Interface, INTERFACE, &version(1, 0, 0))],
        &[&organization.authority],
    )
    .unwrap_err();
    assert!(wrong_hash.is(RegistryError::WrongDocumentHash), "{wrong_hash}");

    let stranger = funded(&mut svm, 10 * SOL).unwrap();
    let foreign = organization.publish_as(&mut svm, &stranger, INTERFACE, &document, None).unwrap_err();
    assert!(foreign.is(RegistryError::WrongAuthority), "{foreign}");

    let renamed = organization.publish(&mut svm, "vault.deposit", &document, None).unwrap_err();
    assert!(renamed.is(RegistryError::WrongDocumentId), "the document's own name derives its index: {renamed}");

    let buffer_rent = lamports(&svm, &buffer);
    let index_rent = lamports(&svm, &index);
    let before = lamports(&svm, &authority);
    send(
        &mut svm,
        &[client::publish(
            &publication,
            anchor_lang::sha256(&document),
            registry::PublishedKind::Interface,
            INTERFACE,
            &version(1, 0, 0),
        )],
        &[&organization.authority],
    )
    .unwrap();

    let paid = lamports(&svm, &publication.version) + lamports(&svm, &index) - index_rent + 5_000;
    assert!(svm.get_account(&buffer).is_none_or(|account| account.lamports == 0));
    assert_eq!(lamports(&svm, &authority), before + buffer_rent - paid);
}

#[test]
fn remove_returns_the_version_rent_keeps_the_entry_and_refuses_the_head() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let index = organization.index(DocumentKind::Interface, INTERFACE);
    let first =
        organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.0.0").unwrap(), None).unwrap();
    let second =
        organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.1.0").unwrap(), None).unwrap();
    let change = IndexChange { authority: organization.authority.pubkey(), organization: organization.address, index };
    send(&mut svm, &[change.set_head(&version(1, 1, 0))], &[&organization.authority]).unwrap();

    let recipient = Keypair::new().pubkey();
    let removal = |version_account: Address| Removal {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index,
        version: version_account,
        recipient,
    };

    let head =
        send(&mut svm, &[client::remove(&removal(second), &version(1, 1, 0))], &[&organization.authority]).unwrap_err();
    assert!(head.is(RegistryError::RemovesHead), "{head}");

    let mismatched =
        send(&mut svm, &[client::remove(&removal(second), &version(1, 0, 0))], &[&organization.authority]).unwrap_err();
    assert!(mismatched.is(RegistryError::WrongDocumentId), "{mismatched}");

    let stranger = funded(&mut svm, SOL).unwrap();
    let theirs = Removal { authority: stranger.pubkey(), ..removal(first) };
    let refused = send(&mut svm, &[client::remove(&theirs, &version(1, 0, 0))], &[&stranger]).unwrap_err();
    assert!(refused.is(RegistryError::WrongAuthority), "{refused}");

    let index_rent = lamports(&svm, &index);
    let version_rent = lamports(&svm, &first);
    send(&mut svm, &[client::remove(&removal(first), &version(1, 0, 0))], &[&organization.authority]).unwrap();

    let data = index_data(&svm, &index).unwrap();
    let removed = read_index(&data).unwrap().versions.first().copied().unwrap();
    assert_eq!(read_index(&data).unwrap().versions.len(), 2);
    assert!(removed.removed.get() && !removed.approved.get());
    assert!(svm.get_account(&first).is_none_or(|account| account.lamports == 0));
    assert_eq!(lamports(&svm, &recipient), version_rent);
    assert_eq!(lamports(&svm, &index), index_rent);

    let again =
        send(&mut svm, &[client::remove(&removal(first), &version(1, 0, 0))], &[&organization.authority]).unwrap_err();
    assert!(again.is(ProgramError::UninitializedAccount), "the closed version account does not load: {again}");

    let head = send(&mut svm, &[change.set_head(&version(1, 0, 0))], &[&organization.authority]).unwrap_err();
    assert!(head.is(RegistryError::VersionRemoved), "{head}");
}

/// A removed version keeps its entry, so its id never names other bytes.
#[test]
fn a_removed_version_cannot_be_published_again() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let index = organization.index(DocumentKind::Interface, INTERFACE);
    let document = interface_document(&organization, "1.0.0").unwrap();
    let first = organization.publish(&mut svm, INTERFACE, &document, None).unwrap();
    let removal = Removal {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index,
        version: first,
        recipient: Keypair::new().pubkey(),
    };
    send(&mut svm, &[client::remove(&removal, &version(1, 0, 0))], &[&organization.authority]).unwrap();

    let republished = organization.publish(&mut svm, INTERFACE, &document, None).unwrap_err();

    assert!(republished.is(RegistryError::VersionRemoved), "{republished}");
}

#[test]
fn authorities_of_default_follow_the_organization_authority() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let index = organization.index(DocumentKind::Interface, INTERFACE);
    let successor = funded(&mut svm, 10 * SOL).unwrap();
    let handover = client::set_organization_authority(
        &organization.address,
        &organization.authority.pubkey(),
        &successor.pubkey(),
    );
    send(&mut svm, &[handover], &[&organization.authority]).unwrap();

    let document = interface_document(&organization, "1.0.0").unwrap();
    let old = organization.publish(&mut svm, INTERFACE, &document, None).unwrap_err();
    assert!(old.is(RegistryError::WrongAuthority), "{old}");
    organization.publish_as(&mut svm, &successor, INTERFACE, &document, None).unwrap();

    let publisher = funded(&mut svm, 10 * SOL).unwrap();
    let change = IndexChange { authority: successor.pubkey(), organization: organization.address, index };
    send(&mut svm, &[change.set_update_authority(&publisher.pubkey())], &[&successor]).unwrap();

    let next = interface_document(&organization, "1.1.0").unwrap();
    let organization_authority = organization.publish_as(&mut svm, &successor, INTERFACE, &next, None).unwrap_err();
    assert!(organization_authority.is(RegistryError::WrongAuthority), "{organization_authority}");
    organization.publish_as(&mut svm, &publisher, INTERFACE, &next, None).unwrap();

    let stolen = IndexChange { authority: successor.pubkey(), organization: organization.address, index };
    let refused = send(&mut svm, &[stolen.set_update_authority(&successor.pubkey())], &[&successor]).unwrap_err();
    assert!(refused.is(RegistryError::WrongAuthority), "{refused}");
}

/// The interface `token.transfer` 1.0.0 and the implementation `system.token.transfer` 1.0.0, neither
/// approved.
pub(crate) struct Implemented {
    pub svm: LiteSVM,
    pub organization: Organization,
    pub interface_index: Address,
    pub implementation_index: Address,
}

pub(crate) fn implemented() -> Result<Implemented, Failure> {
    let mut svm = svm()?;
    let organization = Organization::create(&mut svm, "solana.org")?;
    let interface_index = organization.index(DocumentKind::Interface, INTERFACE);
    organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.0.0")?, None)?;

    let implementation_index = organization.index(DocumentKind::Implementation, IMPLEMENTATION);
    let document = implementation_document(&organization, "1.0.0")?;
    organization.publish(&mut svm, IMPLEMENTATION, &document, Some(interface_index))?;

    Ok(Implemented { svm, organization, interface_index, implementation_index })
}

/// Every message prints a document's name, and every seed uses its hash, so `publish` refuses a
/// name that does not hash to the id's name hash. Before, a document could carry any name text.
#[test]
fn publish_refuses_a_name_that_is_not_its_ids() {
    let Implemented { mut svm, organization, interface_index, .. } = implemented().unwrap();
    let document = implementation_document(&organization, "1.0.1").unwrap();
    let parsed = intents_spec::Implementation::parse(&document).unwrap();
    let last_of = |text: &[u8], len: usize| text.as_ptr().addr() - document.as_ptr().addr() + len - 1;
    let name = parsed.name().unwrap();
    let id_text = parsed.id_text().unwrap();
    let in_id_text = id_text.len() - "@1.0.1".len();
    let mut renamed = document.clone();
    renamed[last_of(name, name.len())] = b'x';
    renamed[last_of(id_text, in_id_text)] = b'x';
    assert!(intents_spec::Implementation::parse(&renamed).is_ok());

    let failed = organization.publish(&mut svm, IMPLEMENTATION, &renamed, Some(interface_index)).unwrap_err();
    assert!(failed.is(RegistryError::WrongNameHash), "{failed}");
    organization.publish(&mut svm, IMPLEMENTATION, &document, Some(interface_index)).unwrap();
}

/// A text prints the id text with no organization account, so `publish` refuses an id text that
/// names another organization.
#[test]
fn publish_refuses_an_id_text_of_another_organization() {
    let Implemented { mut svm, organization, interface_index, .. } = implemented().unwrap();
    let document = implementation_document(&organization, "1.0.1").unwrap();
    let id_text = intents_spec::Implementation::parse(&document).unwrap().id_text().unwrap();
    let start = id_text.as_ptr().addr() - document.as_ptr().addr();
    let mut other = document.clone();
    other[start..start + "solana.orb".len()].copy_from_slice(b"solana.orb");
    assert!(intents_spec::Implementation::parse(&other).is_ok());

    let failed = organization.publish(&mut svm, IMPLEMENTATION, &other, Some(interface_index)).unwrap_err();
    assert!(failed.is(RegistryError::WrongDocumentId), "{failed}");
    organization.publish(&mut svm, IMPLEMENTATION, &document, Some(interface_index)).unwrap();
}

/// `token.transfer` at `version`, with its first two inputs swapped.
fn swapped_interface_document(organization: &Organization, version: &str) -> Result<Vec<u8>, Failure> {
    let text =
        definitions::TOKEN_TRANSFER.replace(r#""version": "1.1.0""#, &format!(r#""version": "{version}""#)).replace(
            r#"{ "name": "from", "type": "address", "signer": true },
    { "name": "to", "type": "address" },"#,
            r#"{ "name": "to", "type": "address" },
    { "name": "from", "type": "address", "signer": true },"#,
        );

    Ok(catalog(organization).compile_interface(&text).map_err(report)?.bytes.clone())
}

/// Implementations bind an interface's inputs by position across its major. Before `publish`
/// checked the versions beside a new one, a minor version could swap two inputs, and every approved
/// implementation passed each value where the other belongs.
#[test]
fn publish_keeps_the_inputs_of_the_versions_beside_an_interface_version() {
    let Implemented { mut svm, organization, .. } = implemented().unwrap();

    let swapped = swapped_interface_document(&organization, "1.1.0").unwrap();
    let failed = organization.publish(&mut svm, INTERFACE, &swapped, None).unwrap_err();
    assert!(failed.is(RegistryError::IncompatibleVersion), "{failed}");

    organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.2.0").unwrap(), None).unwrap();
    let between = swapped_interface_document(&organization, "1.1.5").unwrap();
    let failed = organization.publish(&mut svm, INTERFACE, &between, None).unwrap_err();
    assert!(failed.is(RegistryError::IncompatibleVersion), "{failed}");

    let next_major = swapped_interface_document(&organization, "2.0.0").unwrap();
    organization.publish(&mut svm, INTERFACE, &next_major, None).unwrap();
    organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.1.0").unwrap(), None).unwrap();
}

#[test]
fn approves_implementations_and_versions_only_with_the_approve_authority() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let stranger = funded(&mut svm, SOL).unwrap();
    let mut approval = organization.approval(&interface_index, &implementation_index);

    let theirs = client::Approval {
        authority: stranger.pubkey(),
        ..organization.approval(&interface_index, &implementation_index)
    };
    let refused = send(&mut svm, &[theirs.approve(&stranger.pubkey(), &version(1, 0, 0))], &[&stranger]).unwrap_err();
    assert!(refused.is(RegistryError::WrongAuthority), "{refused}");

    organization.approve(&mut svm, &approval, &version(1, 0, 0)).unwrap();
    let interface = index_data(&svm, &interface_index).unwrap();
    let implementation = index_data(&svm, &implementation_index).unwrap();
    assert!(read_index(&interface).unwrap().approves(&implementation_index));
    assert!(read_index(&implementation).unwrap().entry(&semver(1, 0, 0)).unwrap().approved.get());

    let twice = send(
        &mut svm,
        &[approval.approve(&organization.authority.pubkey(), &version(1, 0, 0))],
        &[&organization.authority],
    );
    assert!(twice.unwrap_err().is(RegistryError::AlreadyApproved));

    let approver = funded(&mut svm, SOL).unwrap();
    let change = IndexChange {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: interface_index,
    };
    send(&mut svm, &[change.set_approve_authority(&approver.pubkey())], &[&organization.authority]).unwrap();
    let recipient = funded(&mut svm, SOL).unwrap().pubkey();
    let old = send(&mut svm, &[approval.unapprove_version(&version(1, 0, 0))], &[&organization.authority]);
    assert!(old.unwrap_err().is(RegistryError::WrongAuthority));

    approval.authority = approver.pubkey();
    send(&mut svm, &[approval.unapprove_version(&version(1, 0, 0))], &[&approver]).unwrap();
    let implementation = index_data(&svm, &implementation_index).unwrap();
    assert!(!read_index(&implementation).unwrap().entry(&semver(1, 0, 0)).unwrap().approved.get());

    let before = lamports(&svm, &interface_index);
    send(&mut svm, &[approval.unlist(&recipient)], &[&approver]).unwrap();
    let interface = index_data(&svm, &interface_index).unwrap();
    assert!(read_index(&interface).unwrap().approved.is_empty());
    assert_eq!(lamports(&svm, &recipient), SOL + before - lamports(&svm, &interface_index));
}

/// The link from the implementation index to the interface index does not prove the kind of either.
#[test]
fn approvals_and_pins_refuse_an_index_of_another_kind() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let approval = organization.approval(&interface_index, &implementation_index);
    let authority = organization.authority.pubkey();
    let document =
        client::version_address(DocumentKind::Implementation, &organization.address, IMPLEMENTATION, &version(1, 0, 0))
            .unwrap();
    let pin = client::DeployedBuilder { program: authority, program_data: authority, slot: 0 };

    for index in [interface_index, implementation_index] {
        let stored = svm.get_account(&index).unwrap();
        let mut other_kind = stored.clone();
        other_kind.data[8] = DocumentKind::Circuit.code();
        svm.set_account(index, other_kind).unwrap();

        let calls = [
            approval.approve(&authority, &version(1, 0, 0)),
            approval.unapprove_version(&version(1, 0, 0)),
            approval.set_builder_pin(&document, &version(1, 0, 0), &pin),
        ];

        for call in calls {
            let refused = send(&mut svm, &[call], &[&organization.authority]).unwrap_err();
            assert!(refused.is(RegistryError::WrongIndexKind), "{refused}");
        }

        svm.set_account(index, stored).unwrap();
    }
}

/// A version's approval changes only on the index of an implementation of the interface. A copy of
/// the interface index has the same organization and approve authority at another address.
#[test]
fn approvals_refuse_an_implementation_of_another_interface() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let copy = Address::new_unique();
    svm.set_account(copy, svm.get_account(&interface_index).unwrap()).unwrap();
    let approval = organization.approval(&copy, &implementation_index);
    let authority = organization.authority.pubkey();

    for call in [approval.approve(&authority, &version(1, 0, 0)), approval.unapprove_version(&version(1, 0, 0))] {
        let refused = send(&mut svm, &[call], &[&organization.authority]).unwrap_err();
        assert!(refused.is(RegistryError::WrongAccount), "{refused}");
    }
}

/// An approval of a listed implementation keeps its other approved versions. An approval that lists
/// the implementation again approves only the version that it names, so the stale approval of 1.0.0
/// from before the unlisting does not come back (F10).
#[test]
fn relisting_an_implementation_approves_only_the_version_that_it_names() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let approval = organization.approval(&interface_index, &implementation_index);
    let next = implementation_document(&organization, "1.0.1").unwrap();
    organization.publish(&mut svm, IMPLEMENTATION, &next, Some(interface_index)).unwrap();
    let approved = |svm: &LiteSVM| {
        let data = index_data(svm, &implementation_index).unwrap();
        read_index(&data).unwrap().versions.iter().map(|entry| entry.approved.get()).collect::<Vec<_>>()
    };

    organization.approve(&mut svm, &approval, &version(1, 0, 0)).unwrap();
    organization.approve(&mut svm, &approval, &version(1, 0, 1)).unwrap();
    assert_eq!(approved(&svm), [true, true]);

    let recipient = organization.authority.pubkey();
    send(&mut svm, &[approval.unlist(&recipient)], &[&organization.authority]).unwrap();
    assert_eq!(approved(&svm), [true, true], "an unlisting keeps the bits, and the list decides");

    organization.approve(&mut svm, &approval, &version(1, 0, 1)).unwrap();
    assert_eq!(approved(&svm), [false, true]);
}

/// An unlisting reads the implementation index only as a key in the list, so the approve authority
/// can unlist an implementation whose index no longer parses, such as after a layout change.
#[test]
fn the_approve_authority_unlists_an_implementation_whose_index_does_not_parse() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let approval = organization.approval(&interface_index, &implementation_index);
    organization.approve(&mut svm, &approval, &version(1, 0, 0)).unwrap();

    let mut broken = svm.get_account(&implementation_index).unwrap();
    broken.data.truncate(broken.data.len() - 1);
    svm.set_account(implementation_index, broken).unwrap();

    let recipient = organization.authority.pubkey();
    let version_change = send(&mut svm, &[approval.unapprove_version(&version(1, 0, 0))], &[&organization.authority]);
    assert!(version_change.is_err(), "a version change reads the implementation index");
    send(&mut svm, &[approval.unlist(&recipient)], &[&organization.authority]).unwrap();
    let interface = index_data(&svm, &interface_index).unwrap();
    assert!(read_index(&interface).unwrap().approved.is_empty());
}

#[test]
fn the_approval_policy_approves_new_versions_of_an_approved_implementation() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let approval = organization.approval(&interface_index, &implementation_index);
    let change = IndexChange {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: interface_index,
    };

    organization
        .publish(
            &mut svm,
            IMPLEMENTATION,
            &implementation_document(&organization, "1.0.1").unwrap(),
            Some(interface_index),
        )
        .unwrap();
    send(&mut svm, &[change.set_approval_policy(true)], &[&organization.authority]).unwrap();
    organization
        .publish(
            &mut svm,
            IMPLEMENTATION,
            &implementation_document(&organization, "1.0.2").unwrap(),
            Some(interface_index),
        )
        .unwrap();

    organization.approve(&mut svm, &approval, &version(1, 0, 0)).unwrap();
    organization
        .publish(
            &mut svm,
            IMPLEMENTATION,
            &implementation_document(&organization, "1.0.3").unwrap(),
            Some(interface_index),
        )
        .unwrap();

    let data = index_data(&svm, &implementation_index).unwrap();
    let approved: Vec<bool> = read_index(&data).unwrap().versions.iter().map(|entry| entry.approved.get()).collect();
    assert_eq!(approved, [true, false, false, true]);
}

/// `system.token.transfer` at `version`, with `from` in its compiled message replaced by `to` of the
/// same length. The compiler never sees the edited message, so only `publish` checks it.
fn edited_message(organization: &Organization, version: &str, from: &str, to: &str) -> Result<Vec<u8>, Failure> {
    let mut document = implementation_document(organization, version)?;
    let at = document
        .windows(from.len())
        .position(|window| window == from.as_bytes())
        .ok_or_else(|| failure(format!("the message holds no `{from}`")))?;
    document
        .get_mut(at..)
        .and_then(|rest| rest.get_mut(..to.len()))
        .ok_or_else(|| failure("the edit is too long".into()))?
        .copy_from_slice(to.as_bytes());
    intents_spec::Implementation::parse(&document).map_err(|error| failure(error.to_string()))?;

    Ok(document)
}

/// An approved implementation's publisher ships a version whose message runs a value into the text
/// after it, so two intents print one text. The interface's policy would approve it with no review,
/// so `publish` refuses it.
#[test]
fn publish_refuses_an_auto_approved_version_whose_message_is_ambiguous() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let change = IndexChange {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: interface_index,
    };
    send(&mut svm, &[change.set_approval_policy(true)], &[&organization.authority]).unwrap();
    organization
        .approve(&mut svm, &organization.approval(&interface_index, &implementation_index), &version(1, 0, 0))
        .unwrap();

    let ambiguous = edited_message(&organization, "1.0.1", "} to {", "}_to {").unwrap();
    let refused = organization.publish(&mut svm, IMPLEMENTATION, &ambiguous, Some(interface_index)).unwrap_err();
    assert!(refused.is(RegistryError::AmbiguousMessage), "{refused}");

    let document = implementation_document(&organization, "1.0.1").unwrap();
    organization.publish(&mut svm, IMPLEMENTATION, &document, Some(interface_index)).unwrap();
    let data = index_data(&svm, &implementation_index).unwrap();
    assert!(read_index(&data).unwrap().versions.iter().all(|entry| entry.approved.get()));
}

/// A message that leaves out the recipient lets a relay swap the recipient under the owner's
/// signed text, so `publish` refuses it.
#[test]
fn publish_refuses_a_version_whose_message_leaves_out_an_input() {
    let Implemented { mut svm, organization, interface_index, .. } = implemented().unwrap();
    let mut unprinted = implementation_document(&organization, "1.0.1").unwrap();
    let opened = unprinted.windows(5).position(|window| window == b" to {").unwrap() + 4;
    let closed = opened + unprinted[opened..].iter().position(|byte| *byte == b'}').unwrap();
    unprinted[opened] = b'(';
    unprinted[closed] = b')';

    let refused = organization.publish(&mut svm, IMPLEMENTATION, &unprinted, Some(interface_index)).unwrap_err();
    assert!(refused.is(RegistryError::UnprintedInput), "{refused}");
}

/// `token.transfer` at `version`, with an optional `referrer` address after its inputs.
fn referrer_interface_document(organization: &Organization, version: &str) -> Result<Vec<u8>, Failure> {
    let text =
        definitions::TOKEN_TRANSFER.replace(r#""version": "1.1.0""#, &format!(r#""version": "{version}""#)).replace(
            r#"{ "name": "memo", "type": "string", "optional": true }"#,
            r#"{ "name": "memo", "type": "string", "optional": true },
    { "name": "referrer", "type": "address", "optional": true }"#,
        );

    Ok(catalog(organization).compile_interface(&text).map_err(report)?.bytes.clone())
}

/// An implementation of `^1.0` whose recipient account reads input 5, which only `1.1` declares.
/// The message prints every input of `1.0`. At `1.1` the relay would choose the recipient after
/// the owner signs, so `publish` refuses an index past the inputs of the implemented version.
#[test]
fn publish_refuses_an_input_that_the_implemented_version_does_not_declare() {
    let Implemented { mut svm, organization, interface_index, .. } = implemented().unwrap();
    let minor = referrer_interface_document(&organization, "1.1.0").unwrap();
    organization.publish(&mut svm, INTERFACE, &minor, None).unwrap();

    let mut document = implementation_document(&organization, "1.0.1").unwrap();
    let parsed = intents_spec::Implementation::parse(&document).unwrap();
    let recipient = parsed.accounts().unwrap().get(1).unwrap();
    let at = core::ptr::from_ref(&recipient.address).addr() - document.as_ptr().addr();
    let referrer = intents_spec::AddressSource::value(intents_spec::ValueRef::Input(intents_spec::Index::new(5)));
    document[at..at + 7].copy_from_slice(bytemuck::bytes_of(&referrer));

    let refused = organization.publish(&mut svm, IMPLEMENTATION, &document, Some(interface_index)).unwrap_err();
    assert!(refused.is(RegistryError::BadDocument), "{refused}");
}

/// `system.token.transfer` as an endpoint's instructions, at tier 2.
fn remote_text(version: &str) -> String {
    format!(
        r#"{{
  "spec": "intents@1", "kind": "implementation", "id": "solana.org/system.token.transfer", "version": "{version}",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d", "implements": "solana.org/token.transfer@^1",
  "message": "transfer {{inputs.amount}} of {{inputs.mint}} to {{inputs.to}} by an endpoint; memo {{inputs.memo}}",
  "recipe": {{ "kind": "remote", "url": "https://example.invalid", "returns": "instructions" }},
  "postConditions": [{{ "invokesOnly": ["11111111111111111111111111111111"] }}]
}}"#
    )
}

fn remote_document(organization: &Organization, version: &str) -> Result<Vec<u8>, Failure> {
    let mut catalog = catalog(organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;

    Ok(catalog.compile_implementation(&remote_text(version)).map_err(report)?.bytes.clone())
}

/// The policy carries an approval only to a version whose tier is no worse than the highest
/// approved version's, so a builder replaced by an endpoint needs its own approval.
#[test]
fn the_approval_policy_keeps_a_version_at_its_tier() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let approval = organization.approval(&interface_index, &implementation_index);
    let change = IndexChange {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: interface_index,
    };
    send(&mut svm, &[change.set_approval_policy(true)], &[&organization.authority]).unwrap();
    organization.approve(&mut svm, &approval, &version(1, 0, 0)).unwrap();

    let static_document = implementation_document(&organization, "1.0.1").unwrap();
    organization.publish(&mut svm, IMPLEMENTATION, &static_document, Some(interface_index)).unwrap();
    let remote = remote_document(&organization, "1.0.2").unwrap();
    organization.publish(&mut svm, IMPLEMENTATION, &remote, Some(interface_index)).unwrap();

    let data = index_data(&svm, &implementation_index).unwrap();
    let entries = read_index(&data).unwrap().versions;
    let approved: Vec<bool> = entries.iter().map(|entry| entry.approved.get()).collect();
    let tiers: Vec<u8> = entries.iter().map(|entry| entry.tier).collect();

    assert_eq!(approved, [true, true, false]);
    assert_eq!(tiers, [1, 1, 2]);
}

/// `token.transfer` as an endpoint's instructions under another name, the replacement of a
/// deprecated implementation.
fn replacement_document(organization: &Organization) -> Result<Vec<u8>, Failure> {
    let mut catalog = catalog(organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
    let text = remote_text("1.0.0").replace("solana.org/system.token.transfer", "solana.org/remote-transfer");

    Ok(catalog.compile_implementation(&text).map_err(report)?.bytes.clone())
}

/// The update authority deprecates an implementation in favor of another of the same interface, and
/// clears the mark. An interface is no replacement for an implementation, and neither is the
/// implementation itself. Only a deprecation takes a replacement.
#[test]
fn the_update_authority_deprecates_an_implementation_for_a_replacement() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let other = replacement_document(&organization).unwrap();
    organization.publish(&mut svm, "remote-transfer", &other, Some(interface_index)).unwrap();
    let replacement = organization.index(DocumentKind::Implementation, "remote-transfer");
    let change = IndexChange {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: implementation_index,
    };
    let deprecation = |svm: &LiteSVM| {
        let data = index_data(svm, &implementation_index).unwrap();
        intents_registry_client::IndexView::parse(&data).unwrap().deprecation()
    };

    send(&mut svm, &[change.set_deprecation(true, Some(replacement), 1_800_000_000)], &[&organization.authority])
        .unwrap();
    assert_eq!(
        deprecation(&svm),
        Some(intents_registry_client::Deprecation {
            replaced_by: Some(intents_spec::Address(replacement.to_bytes())),
            end_of_life: Some(1_800_000_000),
        })
    );

    let interface_instead = change.set_deprecation(true, Some(interface_index), 0);
    let refused = send(&mut svm, &[interface_instead], &[&organization.authority]).unwrap_err();
    assert!(refused.is(RegistryError::WrongReplacement), "{refused}");

    let itself = change.set_deprecation(true, Some(implementation_index), 0);
    let refused = send(&mut svm, &[itself], &[&organization.authority]).unwrap_err();
    assert!(refused.is(ProgramError::AccountBorrowFailed), "{refused}");

    let head =
        change.update_index(registry::IndexUpdate::SetHead(client::version_args(&version(1, 0, 0))), Some(replacement));
    let refused = send(&mut svm, &[head], &[&organization.authority]).unwrap_err();
    assert!(refused.is(RegistryError::WrongReplacement), "{refused}");

    let stranger = funded(&mut svm, SOL).unwrap();
    let by_stranger = IndexChange { authority: stranger.pubkey(), ..change };
    let refused = send(&mut svm, &[by_stranger.set_deprecation(true, None, 0)], &[&stranger]).unwrap_err();
    assert!(refused.is(RegistryError::WrongAuthority), "{refused}");

    send(&mut svm, &[change.set_deprecation(false, None, 0)], &[&organization.authority]).unwrap();
    assert_eq!(deprecation(&svm), None);
}

/// An index change takes the index's own organization, so the authority of another organization
/// cannot change the index by naming its own organization.
#[test]
fn an_index_change_takes_the_organization_of_the_index() {
    let Implemented { mut svm, interface_index, .. } = implemented().unwrap();
    let other = Organization::create(&mut svm, "other.org").unwrap();
    let change =
        IndexChange { authority: other.authority.pubkey(), organization: other.address, index: interface_index };

    let refused =
        send(&mut svm, &[change.set_update_authority(&other.authority.pubkey())], &[&other.authority]).unwrap_err();
    assert!(refused.is(RegistryError::WrongAccount), "{refused}");

    let refused = send(&mut svm, &[change.set_approval_policy(true)], &[&other.authority]).unwrap_err();
    assert!(refused.is(RegistryError::WrongAccount), "{refused}");
}

/// Only an interface index has an approve authority and an approval policy.
#[test]
fn the_approval_policy_is_only_on_an_interface_index() {
    let Implemented { mut svm, organization, implementation_index, .. } = implemented().unwrap();
    let change = IndexChange {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: implementation_index,
    };

    let refused = send(&mut svm, &[change.set_approval_policy(true)], &[&organization.authority]).unwrap_err();
    assert!(refused.is(RegistryError::WrongIndexKind), "{refused}");

    let refused =
        send(&mut svm, &[change.set_approve_authority(&organization.authority.pubkey())], &[&organization.authority])
            .unwrap_err();
    assert!(refused.is(RegistryError::WrongIndexKind), "{refused}");
}

/// Only the organization authority publishes the first version of a name, which creates its index.
/// An update authority that the organization names publishes later versions, and a publish keeps
/// the index's authorities.
#[test]
fn only_the_organization_authority_publishes_the_first_version_of_a_name() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let publisher = funded(&mut svm, 10 * SOL).unwrap();
    let index = organization.index(DocumentKind::Interface, INTERFACE);

    let first = interface_document(&organization, "1.0.0").unwrap();
    let refused = organization.publish_as(&mut svm, &publisher, INTERFACE, &first, None).unwrap_err();
    assert!(refused.is(RegistryError::WrongAuthority), "{refused}");
    organization.publish(&mut svm, INTERFACE, &first, None).unwrap();

    let change = IndexChange { authority: organization.authority.pubkey(), organization: organization.address, index };
    send(&mut svm, &[change.set_update_authority(&publisher.pubkey())], &[&organization.authority]).unwrap();
    let next = interface_document(&organization, "1.1.0").unwrap();
    organization.publish_as(&mut svm, &publisher, INTERFACE, &next, None).unwrap();

    let data = index_data(&svm, &index).unwrap();
    let parsed = read_index(&data).unwrap();
    assert_eq!(parsed.header.update_authority, publisher.pubkey(), "a later publish keeps the authorities");
    assert_eq!(parsed.versions.len(), 2);
}

/// The first version of an implementation links its new index to the interface index, and only
/// after publish checks that index against the implementation's `implements`. An interface index of
/// another organization is refused, and no index is created.
#[test]
fn the_first_version_links_its_index_only_to_the_interface_that_it_implements() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let other = Organization::create(&mut svm, "other.org").unwrap();
    let interface_index = organization.index(DocumentKind::Interface, INTERFACE);
    let other_index = other.index(DocumentKind::Interface, INTERFACE);
    organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.0.0").unwrap(), None).unwrap();
    let text = definitions::TOKEN_TRANSFER.replace("solana.org", "other.org");
    let theirs = catalog(&other).compile_interface(&text).map_err(report).unwrap().bytes.clone();
    other.publish(&mut svm, INTERFACE, &theirs, None).unwrap();
    let document = implementation_document(&organization, "1.0.0").unwrap();
    let implementation_index = organization.index(DocumentKind::Implementation, IMPLEMENTATION);

    let wrong = organization.publish(&mut svm, IMPLEMENTATION, &document, Some(other_index)).unwrap_err();
    assert!(wrong.is(RegistryError::WrongDocumentId), "{wrong}");
    assert!(svm.get_account(&implementation_index).is_none_or(|account| account.data.is_empty()));

    organization.publish(&mut svm, IMPLEMENTATION, &document, Some(interface_index)).unwrap();
    let data = index_data(&svm, &implementation_index).unwrap();
    assert_eq!(read_index(&data).unwrap().header.interface, interface_index);
}

#[test]
fn an_implementation_must_name_a_published_interface_version() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let interface_index = organization.index(DocumentKind::Interface, INTERFACE);
    organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.1.0").unwrap(), None).unwrap();
    let document = implementation_document(&organization, "1.0.0").unwrap();

    let unpublished = organization.publish(&mut svm, IMPLEMENTATION, &document, Some(interface_index)).unwrap_err();
    assert!(unpublished.is(RegistryError::InterfaceVersionNotPublished), "{unpublished}");

    let without_interface = organization.publish(&mut svm, IMPLEMENTATION, &document, None).unwrap_err();
    assert!(without_interface.is(RegistryError::WrongAccount), "{without_interface}");
    assert_eq!(DocumentTarget::of(&document).unwrap().kind, DocumentKind::Implementation);
}

/// A deployment serves one cluster, so it refuses an implementation for another.
#[test]
fn publish_refuses_an_implementation_of_another_cluster() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let interface_index = organization.index(DocumentKind::Interface, INTERFACE);
    organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.0.0").unwrap(), None).unwrap();
    let devnet =
        first_interface(definitions::SYSTEM_TRANSFER).replace("5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d", "devnet");
    let mut catalog = catalog(&organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).unwrap();
    let document = catalog.compile_implementation(&devnet).unwrap().bytes.clone();

    let refused = organization.publish(&mut svm, IMPLEMENTATION, &document, Some(interface_index)).unwrap_err();
    assert!(refused.is(RegistryError::WrongCluster), "{refused}");

    let mainnet = implementation_document(&organization, "1.0.0").unwrap();
    organization.publish(&mut svm, IMPLEMENTATION, &mainnet, Some(interface_index)).unwrap();
}

#[test]
fn a_buffer_takes_writes_in_range_and_returns_its_rent() {
    let mut svm = svm().unwrap();
    let writer = funded(&mut svm, SOL).unwrap();
    let start = client::write_buffer(&writer.pubkey(), 1, 4, 0, &[1, 2]);
    send(&mut svm, &[start], &[&writer]).unwrap();

    let past_end = client::write_buffer(&writer.pubkey(), 1, 4, 3, &[3, 4]);
    assert!(send(&mut svm, &[past_end], &[&writer]).unwrap_err().is(RegistryError::OutOfBuffer));

    let other_length = client::write_buffer(&writer.pubkey(), 1, 5, 2, &[3, 4]);
    assert!(send(&mut svm, &[other_length], &[&writer]).unwrap_err().is(RegistryError::WrongBuffer));

    let buffer = client::buffer_address(&writer.pubkey(), 1);
    let stranger = funded(&mut svm, SOL).unwrap();
    let theirs = send(&mut svm, &[client::close_buffer(&stranger.pubkey(), &buffer)], &[&stranger]).unwrap_err();
    assert!(theirs.is(RegistryError::WrongBuffer));

    let rent = lamports(&svm, &buffer);
    let before = lamports(&svm, &writer.pubkey());
    send(&mut svm, &[client::close_buffer(&writer.pubkey(), &buffer)], &[&writer]).unwrap();
    assert_eq!(lamports(&svm, &writer.pubkey()), before + rent - 5_000);
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(12))]

    /// Each listing and unlisting keeps the approved list sorted by address, with each index once.
    #[test]
    fn listings_keep_the_approved_list_sorted_and_unique(
        changes in proptest::collection::vec((proptest::bool::ANY, 0u8..8), 1..20),
    ) {
        let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
        let copied = svm.get_account(&implementation_index).unwrap();
        let indexes: Vec<Address> = (0u8..8).map(|byte| Address::new_from_array([byte.wrapping_mul(29).wrapping_add(3); 32])).collect();
        for index in &indexes {
            svm.set_account(*index, copied.clone()).unwrap();
        }
        let recipient = funded(&mut svm, SOL).unwrap().pubkey();
        let mut held = std::collections::BTreeSet::new();

        for (lists, at) in changes {
            let index = indexes[usize::from(at)];
            let approval = client::Approval {
                implementation_index: index,
                ..organization.approval(&interface_index, &implementation_index)
            };
            let sent = match lists {
                true => organization.approve(&mut svm, &approval, &version(1, 0, 0)),
                false => send(&mut svm, &[approval.unlist(&recipient)], &[&organization.authority]).map(drop),
            };

            match (lists, held.contains(&index.to_bytes())) {
                (true, false) => { sent.unwrap(); held.insert(index.to_bytes()); }
                (false, true) => { sent.unwrap(); held.remove(&index.to_bytes()); }
                (true, true) => proptest::prop_assert!(sent.unwrap_err().is(RegistryError::AlreadyApproved)),
                (false, false) => proptest::prop_assert!(sent.unwrap_err().is(RegistryError::NotApproved)),
            }

            let interface = index_data(&svm, &interface_index).unwrap();
            let stored: Vec<[u8; 32]> = read_index(&interface).unwrap().approved.iter().map(Address::to_bytes).collect();
            proptest::prop_assert_eq!(stored, held.iter().copied().collect::<Vec<_>>());
        }
    }
}

/// An index of the earlier `VersionIndexV1` kept its approved list unsorted, so it does not load.
#[test]
fn an_index_of_the_earlier_layout_does_not_load() {
    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let approval = organization.approval(&interface_index, &implementation_index);
    let mut account = svm.get_account(&interface_index).unwrap();
    account.data[..8].copy_from_slice(&[177, 63, 132, 129, 187, 8, 159, 245]);
    svm.set_account(interface_index, account).unwrap();

    let refused = organization.approve(&mut svm, &approval, &version(1, 0, 0)).unwrap_err();
    assert!(refused.is(anchor_lang::prelude::ProgramError::InvalidAccountData), "{refused}");
}
