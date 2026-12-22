//! A wrong account in each field whose type or constraint checks it.

use anchor_lang::prelude::ProgramError;
use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, InstructionData};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_registry_client as registry_client;
use intents_spec::wire::{DocumentKind, SemverV1};
use registry::RegistryError;
use solana_account::Account;

use crate::client::{self, version, DeployedBuilder, Publication, Removal};
use crate::fixture::{write_buffer, Organization};
use crate::flows::{implementation_document, implemented, interface_document, Implemented, IMPLEMENTATION, INTERFACE};
use crate::intents::spec_address;
use crate::labels::{entry, solana};
use crate::svm::{failure, funded, registry_admin, send, svm, unconfigured_svm, Failure, SOL};

const TOKEN_PROGRAM: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

/// An account of the registry with an unknown discriminator, and an account of another program.
pub(crate) fn other_layouts() -> [Account; 2] {
    [registry::ID, TOKEN_PROGRAM].map(|owner| Account {
        lamports: SOL,
        data: vec![0xAA; 200],
        owner,
        ..Account::default()
    })
}

/// Checks that `call` refuses each other layout at `address` when it loads the account. Puts the
/// stored account back.
fn refuses_other_layouts(
    svm: &mut LiteSVM,
    address: Address,
    call: &Instruction,
    signer: &Keypair,
) -> Result<(), Failure> {
    let stored = svm.get_account(&address).unwrap_or_default();
    for other in other_layouts() {
        svm.set_account(address, other).map_err(|error| failure(format!("{error:?}")))?;

        // A `Slab` refuses another owner with `IllegalOwner`.
        match send(svm, std::slice::from_ref(call), &[signer]) {
            Err(refused) if refused.is(ProgramError::InvalidAccountData) || refused.is(ProgramError::IllegalOwner) => {}
            Err(refused) => return Err(refused),
            Ok(_) => return Err(failure(format!("{address} holds another layout"))),
        }
    }

    svm.set_account(address, stored).map_err(|error| failure(format!("{error:?}")))
}

/// The publication of `document` as `kind`, with the buffer that holds it.
fn publication(
    svm: &mut LiteSVM,
    organization: &Organization,
    (kind, name, version): (DocumentKind, &str, SemverV1),
    document: &[u8],
) -> Result<Publication, Failure> {
    let authority = organization.authority.pubkey();

    Ok(Publication {
        payer: authority,
        authority,
        organization: organization.address,
        index: organization.index(kind, name),
        buffer: write_buffer(svm, &organization.authority, document)?,
        buffer_writer: authority,
        version: client::version_address(kind, &organization.address, name, &version)
            .ok_or_else(|| failure("the kind has no version account".to_owned()))?,
        interface_index: None,
        interface_version: None,
        lower_version: None,
        higher_version: None,
    })
}

#[test]
fn an_account_that_an_instruction_may_create_has_its_own_layout() {
    let mut svm = svm().unwrap();
    let admin = registry_admin();
    let user = funded(&mut svm, SOL).unwrap();
    let (admin_address, user_address) = (spec_address(&admin.pubkey()), spec_address(&user.pubkey()));

    let entries = [entry(&Address::new_unique(), "USDC", "mint")];
    let add = registry_client::add_labels(&user_address, &user_address, &user_address, "", &entries).unwrap();
    let book = registry_client::labels_address(&user_address, "").unwrap();
    refuses_other_layouts(&mut svm, Address::new_from_array(book.0), &solana(add), &user).unwrap();

    let buffer = client::buffer_address(&user.pubkey(), 0);
    refuses_other_layouts(&mut svm, buffer, &client::write_buffer(&user.pubkey(), 0, 4, 0, &[1; 4]), &user).unwrap();

    let defaults = Address::new_from_array(registry_client::scope_defaults_address().unwrap().0);
    let set_defaults = solana(registry_client::set_scope_defaults(&admin_address, 300, &[]).unwrap());
    refuses_other_layouts(&mut svm, defaults, &set_defaults, &admin).unwrap();
    send(&mut svm, &[set_defaults], &[&admin]).unwrap();

    let scope = Address::new_from_array(registry_client::own_scope_address(&user_address).unwrap().0);
    let create_scope = solana(registry_client::create_own_scope(&user_address, &user_address).unwrap());
    refuses_other_layouts(&mut svm, scope, &create_scope, &user).unwrap();
    send(&mut svm, &[create_scope], &[&user]).unwrap();
}

#[test]
fn publish_takes_only_its_index_and_the_versions_beside_the_new_one() {
    let Implemented { mut svm, organization, .. } = implemented().unwrap();
    let authority = &organization.authority;
    organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.2.0").unwrap(), None).unwrap();
    let interface_version = |minor| {
        client::version_address(DocumentKind::Interface, &organization.address, INTERFACE, &version(1, minor, 0))
    };
    let (lower, higher) = (interface_version(0).unwrap(), interface_version(2).unwrap());

    let document = interface_document(&organization, "1.1.0").unwrap();
    let hash = anchor_lang::sha256(&document);
    let new = (DocumentKind::Interface, INTERFACE, version(1, 1, 0));
    let between = Publication {
        lower_version: Some(lower),
        higher_version: Some(higher),
        ..publication(&mut svm, &organization, new, &document).unwrap()
    };

    for address in [between.index, lower, higher] {
        refuses_other_layouts(&mut svm, address, &client::publish(&between, hash), authority).unwrap();
    }

    let swapped = Publication { lower_version: Some(higher), higher_version: Some(lower), ..between.clone() };
    let taken = Publication { version: lower, ..between.clone() };

    for wrong in [swapped, taken] {
        let refused = send(&mut svm, &[client::publish(&wrong, hash)], &[authority]).unwrap_err();
        assert!(refused.is(RegistryError::WrongAccount), "{refused}");
    }

    send(&mut svm, &[client::publish(&between, hash)], &[authority]).unwrap();
}

#[test]
fn publish_takes_only_the_interface_version_that_the_implementation_names() {
    let Implemented { mut svm, organization, interface_index, .. } = implemented().unwrap();
    let authority = &organization.authority;
    let second =
        organization.publish(&mut svm, INTERFACE, &interface_document(&organization, "1.2.0").unwrap(), None).unwrap();
    let first =
        client::version_address(DocumentKind::Interface, &organization.address, INTERFACE, &version(1, 0, 0)).unwrap();

    let document = implementation_document(&organization, "1.0.1").unwrap();
    let hash = anchor_lang::sha256(&document);
    let new = (DocumentKind::Implementation, IMPLEMENTATION, version(1, 0, 1));
    let mut implementation = Publication {
        interface_index: Some(interface_index),
        interface_version: Some(first),
        ..publication(&mut svm, &organization, new, &document).unwrap()
    };
    refuses_other_layouts(&mut svm, first, &client::publish(&implementation, hash), authority).unwrap();

    for wrong in [second, Address::new_unique()] {
        implementation.interface_version = Some(wrong);
        let refused = send(&mut svm, &[client::publish(&implementation, hash)], &[authority]).unwrap_err();
        assert!(refused.is(RegistryError::WrongAccount), "{refused}");
    }

    implementation.interface_version = Some(first);
    send(&mut svm, &[client::publish(&implementation, hash)], &[authority]).unwrap();
}

#[test]
fn remove_takes_only_a_version_account() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "chewing.glass").unwrap();
    let document = interface_document(&organization, "1.0.0").unwrap();
    let published = organization.publish(&mut svm, INTERFACE, &document, None).unwrap();
    let removal = Removal {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: organization.index(DocumentKind::Interface, INTERFACE),
        version: published,
        recipient: Address::new_unique(),
    };
    let remove = client::remove(&removal, &version(1, 0, 0));

    refuses_other_layouts(&mut svm, published, &remove, &organization.authority).unwrap();
    send(&mut svm, &[remove], &[&organization.authority]).unwrap();
}

#[test]
fn the_loader_accounts_are_those_of_the_loader() {
    let mut unconfigured = unconfigured_svm().unwrap();
    let admin = registry_admin();
    unconfigured.airdrop(&admin.pubkey(), SOL).unwrap();
    let [upgrade, other] = [admin.pubkey(), Address::new_unique()];
    let initialize = client::initialize_config(&upgrade, &upgrade, &other, &other, &other);
    refuses_other_layouts(&mut unconfigured, client::program_data_address(), &initialize, &admin).unwrap();

    // The program data of another program names the same upgrade authority.
    let copy = unconfigured.get_account(&client::program_data_address()).unwrap();
    unconfigured.set_account(other, copy).unwrap();
    let mut copied = initialize;
    copied.accounts.iter_mut().filter(|meta| meta.pubkey == client::program_data_address()).for_each(|meta| {
        meta.pubkey = other;
    });
    let refused = send(&mut unconfigured, &[copied], &[&admin]).unwrap_err();
    assert!(refused.is(RegistryError::NotUpgradeAuthority), "{refused}");

    let Implemented { mut svm, organization, interface_index, implementation_index } = implemented().unwrap();
    let approval = organization.approval(&interface_index, &implementation_index);
    let document =
        client::version_address(DocumentKind::Implementation, &organization.address, IMPLEMENTATION, &version(1, 0, 0))
            .unwrap();
    let wallet = organization.authority.pubkey();

    for (program, program_data) in [(wallet, client::program_data_address()), (registry::ID, wallet)] {
        let pin = DeployedBuilder { program, program_data, slot: 0 };
        let call = approval.set_builder_pin(&document, &version(1, 0, 0), &pin);
        let refused = send(&mut svm, &[call], &[&organization.authority]).unwrap_err();
        assert!(refused.is(ProgramError::InvalidAccountData), "{refused}");
    }
}

#[test]
fn end_intent_pays_only_an_account_of_the_system_program() {
    let mut svm = svm().unwrap();
    let relay = funded(&mut svm, SOL).unwrap();
    let other = Address::new_unique();
    let [_, token_account] = other_layouts();
    svm.set_account(other, token_account).unwrap();
    let end = Instruction {
        program_id: registry::ID,
        accounts: vec![AccountMeta::new(other, false), AccountMeta::new(Address::new_unique(), false)],
        data: registry::instruction::EndIntent {}.data(),
    };

    let refused = send(&mut svm, &[end], &[&relay]).unwrap_err();
    assert!(refused.is(ProgramError::IllegalOwner), "{refused}");
}
