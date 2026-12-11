//! Labels lists: a user's book and an organization's lists, as `add_labels` and `remove_labels`
//! change them.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use registry::RegistryError;
use sdp_intents_registry_client as registry_client;
use sdp_intents_registry_client::{LabelEntry, RegistryInstruction};
use sdp_intents_spec::labels::Labels;

use sdp_intents_planner::PlanRequest;
use sdp_intents_program_testing::{definitions, prepare, prepare_request, verify, verify_labeled, Documents};

use crate::fixture::{DocumentTarget, Organization};
use crate::intents::{catalog, publish_transfer, spec_address};
use crate::svm::{failure, funded, send, send_plan, svm, Failure, SOL};
use sdp_intents_spec::wire::DocumentKind;

const LABELS_ADD: &str = include_str!("../../../../definitions/chewing.glass/interfaces/labels/add.json");
const SDP_LABELS_ADD: &str = include_str!("../../../../definitions/chewing.glass/implementations/sdp/labels/add.json");

fn solana(instruction: RegistryInstruction) -> Instruction {
    let accounts = instruction
        .accounts
        .iter()
        .map(|meta| AccountMeta {
            pubkey: Address::new_from_array(meta.address.0),
            is_signer: meta.role.signer(),
            is_writable: meta.role.writable(),
        })
        .collect();

    Instruction { program_id: registry::ID, accounts, data: instruction.data }
}

fn entry(address: &Address, label: &str, kind: &str) -> LabelEntry {
    LabelEntry { address: spec_address(address), label: label.to_owned(), kind: kind.to_owned() }
}

fn add(
    svm: &mut LiteSVM,
    signer: &Keypair,
    owner: &Address,
    name: &str,
    entries: &[LabelEntry],
) -> Result<(), Failure> {
    let owner = spec_address(owner);
    let signer_address = spec_address(&signer.pubkey());
    let add = registry_client::add_labels(&signer_address, &signer_address, &owner, name, entries)
        .map_err(|error| failure(error.to_string()))?;

    send(svm, &[solana(add)], &[signer]).map(drop)
}

fn list(svm: &LiteSVM, owner: &Address, name: &str) -> Vec<u8> {
    let address = registry_client::labels_address(&spec_address(owner), name).ok();

    address
        .and_then(|address| svm.get_account(&Address::new_from_array(address.0)))
        .map(|account| account.data)
        .unwrap_or_default()
}

#[test]
fn a_user_writes_a_book_of_one_label_for_each_address() {
    let mut svm = svm().unwrap();
    let user = funded(&mut svm, SOL).unwrap();
    let [usdc, vault, fake] = [Address::new_unique(), Address::new_unique(), Address::new_unique()];

    let entries = [entry(&usdc, "USDC", "mint"), entry(&vault, "Kamino USDC", "kamino.vault")];
    add(&mut svm, &user, &user.pubkey(), "", &entries).unwrap();

    let data = list(&svm, &user.pubkey(), "");
    let book = Labels::parse(&data).unwrap();
    assert_eq!(book.entries.len(), 2);
    assert_eq!(book.kinds.len(), 2);
    let usdc_entry = book.hinted(0, &spec_address(&usdc)).unwrap();
    assert_eq!((usdc_entry.label(), book.kind(usdc_entry)), (Ok("USDC"), Ok("mint")));

    // Another address cannot take a label that the book holds, in any case, so two addresses never
    // read the same.
    for label in ["USDC", "usdc"] {
        let taken = add(&mut svm, &user, &user.pubkey(), "", &[entry(&fake, label, "mint")]).unwrap_err();
        assert!(taken.is(RegistryError::LabelTaken), "{label}: {taken}");
    }

    let twice = [entry(&fake, "Fake", "mint"), entry(&Address::new_unique(), "FAKE", "mint")];
    let taken = add(&mut svm, &user, &user.pubkey(), "", &twice).unwrap_err();
    assert!(taken.is(RegistryError::LabelTaken), "{taken}");

    // A new label for the same address replaces the old one, a change of case included.
    add(&mut svm, &user, &user.pubkey(), "", &[entry(&usdc, "usdc", "mint")]).unwrap();
    add(&mut svm, &user, &user.pubkey(), "", &[entry(&usdc, "USD Coin", "mint")]).unwrap();
    let data = list(&svm, &user.pubkey(), "");
    let book = Labels::parse(&data).unwrap();
    assert_eq!(book.entries.len(), 2);
    assert_eq!(book.hinted(0, &spec_address(&usdc)).unwrap().label(), Ok("USD Coin"));

    let recipient = spec_address(&user.pubkey());
    let remove =
        registry_client::remove_labels(&recipient, &recipient, &recipient, "", &[spec_address(&usdc)]).unwrap();
    send(&mut svm, &[solana(remove)], &[&user]).unwrap();
    let data = list(&svm, &user.pubkey(), "");
    let book = Labels::parse(&data).unwrap();
    assert_eq!(book.entries.len(), 1);
    assert!(book.find(&spec_address(&vault)).is_some());
}

#[test]
fn only_the_owner_or_its_organization_authority_changes_a_list() {
    let mut svm = svm().unwrap();
    let user = funded(&mut svm, SOL).unwrap();
    let other = funded(&mut svm, SOL).unwrap();
    let usdc = Address::new_unique();

    let refused = add(&mut svm, &other, &user.pubkey(), "", &[entry(&usdc, "USDC", "mint")]).unwrap_err();
    assert!(refused.is(RegistryError::WrongAccount), "{refused}");

    let organization = Organization::create(&mut svm, "chewing.glass").unwrap();
    let organization_address = organization.address;
    let tokens = [entry(&usdc, "USDC", "mint")];
    add(&mut svm, &organization.authority, &organization_address, "tokens", &tokens).unwrap();
    assert_eq!(Labels::parse(&list(&svm, &organization_address, "tokens")).unwrap().entries.len(), 1);

    let refused = add(&mut svm, &other, &organization_address, "tokens", &tokens).unwrap_err();
    assert!(refused.is(RegistryError::WrongAuthority), "{refused}");
}

/// A user labels an address with the `labels.add` intent, whose message shows the address in full.
/// A transfer to it then prints the label, and a verifier with the user's book renders the same.
#[test]
fn a_transfer_prints_a_label_that_the_user_added_by_intent() {
    let mut svm = svm().unwrap();
    let published = publish_transfer(&mut svm, definitions::SYSTEM_TRANSFER, true).unwrap();
    let organization = &published.organization;
    let mut labels_catalog = catalog(organization);
    let interface = labels_catalog.compile_interface(LABELS_ADD).unwrap().bytes.clone();
    let implementation = labels_catalog.compile_implementation(SDP_LABELS_ADD).unwrap().bytes.clone();
    let interface_index = organization.index(DocumentKind::Interface, "labels.add");
    organization.publish_head(&mut svm, "labels.add", &interface).unwrap();
    let implementation_index = organization.index(DocumentKind::Implementation, "sdp.labels.add");
    organization.publish(&mut svm, "sdp.labels.add", &implementation, Some(interface_index)).unwrap();
    let version = DocumentTarget::of(&implementation).unwrap().version;
    organization.approve(&mut svm, &organization.approval(&interface_index, &implementation_index), &version).unwrap();

    let user = funded(&mut svm, 10 * SOL).unwrap();
    let treasury = Address::new_unique();
    let add = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/labels.add@^1",
             "implementation": "chewing.glass/sdp.labels.add@^1",
             "inputs": {{ "owner": "{}", "addresses": ["{treasury}"], "labels": ["Treasury"], "kinds": ["wallet"] }} }}"#,
        user.pubkey()
    );
    let intent = labels_catalog.compile_intent(&add).unwrap().bytes;
    let payer = spec_address(&user.pubkey());
    let add_documents = |intent| Documents {
        interface: interface.clone(),
        implementation: implementation.clone(),
        intent,
        fee_payer: payer,
        rent_payer: payer,
    };
    let plan = prepare(&svm, &add_documents(intent)).unwrap();
    assert!(
        plan.message.contains(&format!("label {treasury} as Treasury of kinds wallet in book of")),
        "{}",
        plan.message
    );
    assert!(plan.message.contains("these names are public on-chain"), "{}", plan.message);

    send_plan(&mut svm, &plan, &[&user]).unwrap();

    let book = registry_client::labels_address(&spec_address(&user.pubkey()), "").unwrap();
    let transfer = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
             "implementation": "chewing.glass/system.token.transfer@^1",
             "inputs": {{ "from": "{}", "to": "{treasury}", "mint": "11111111111111111111111111111111", "amount": "{SOL}" }} }}"#,
        user.pubkey()
    );
    let documents = published.compile(&transfer, &user.pubkey()).unwrap();
    let request = PlanRequest { labels: Some(book), ..documents.request() };
    let plan = prepare_request(&svm, &request, Vec::new()).unwrap();
    let labeled = format!("transfer 1 SOL from {} to Treasury\n\n", user.pubkey());
    assert!(plan.message.contains(&labeled), "{}", plan.message);

    let verified = verify_labeled(&svm, &plan.transaction, &[], Some(&book)).unwrap();
    assert_eq!(verified.message, plan.message);
    assert_ne!(verify(&svm, &plan.transaction).unwrap().message, plan.message);

    send_plan(&mut svm, &plan, &[&user]).unwrap();

    // The plan of an add that the registry would refuse fails, so the signer never signs it.
    let other = Address::new_unique();
    let taken = add.replace(&treasury.to_string(), &other.to_string()).replace(r#"["Treasury"]"#, r#"["treasury"]"#);
    let intent = labels_catalog.compile_intent(&taken).unwrap().bytes;
    let refused = prepare(&svm, &add_documents(intent)).unwrap_err();
    let names_the_label = r#"add_labels: the list holds \"treasury\", in some case, for another address"#;
    assert!(format!("{refused:?}").contains(names_the_label), "{refused:?}");

    // `my vault` names only the signer. The plan of an add for another address fails, and the
    // signer's own add plans and lands.
    let other_vault = add.replace(r#"["Treasury"]"#, r#"["My Vault"]"#);
    let intent = labels_catalog.compile_intent(&other_vault).unwrap().bytes;
    let refused = prepare(&svm, &add_documents(intent)).unwrap_err();
    assert!(format!("{refused:?}").contains("names only the owner of its book"), "{refused:?}");
    let own = other_vault.replace(&format!(r#"["{treasury}"]"#), &format!(r#"["{}"]"#, user.pubkey()));
    let plan = prepare(&svm, &add_documents(labels_catalog.compile_intent(&own).unwrap().bytes)).unwrap();
    send_plan(&mut svm, &plan, &[&user]).unwrap();

    // Another sender's request and verifier cannot print this user's labels in its own text (F45).
    let other = funded(&mut svm, 10 * SOL).unwrap();
    let other_transfer = transfer.replace(&user.pubkey().to_string(), &other.pubkey().to_string());
    let documents = published.compile(&other_transfer, &other.pubkey()).unwrap();
    let refused = prepare_request(&svm, &PlanRequest { labels: Some(book), ..documents.request() }, Vec::new());
    assert!(matches!(refused, Err(sdp_intents_planner::PlanError::NotTheSignersBook(_))), "{refused:?}");

    let unlabeled = prepare_request(&svm, &documents.request(), Vec::new()).unwrap();
    assert!(verify_labeled(&svm, &unlabeled.transaction, &[], Some(&book)).is_err());
}

/// A vault's label such as `Vault 0`, and `my vault`, in any case, name only the owner of their book
/// or list. So a text that prints one from the signer's book names the signer.
#[test]
fn my_vault_names_only_the_owner_of_the_book() {
    let mut svm = svm().unwrap();
    let user = funded(&mut svm, SOL).unwrap();
    let other = Address::new_unique();

    for label in ["my vault", "My Vault", "MY VAULT", "Vault 0", "vault 12"] {
        let refused = add(&mut svm, &user, &user.pubkey(), "", &[entry(&other, label, "wallet")]).unwrap_err();
        assert!(refused.is(RegistryError::BadLabel), "{label}: {refused}");
        assert!(refused.logs.iter().any(|line| line.contains("names only the owner of its book")), "{refused}");
    }

    add(&mut svm, &user, &user.pubkey(), "", &[entry(&user.pubkey(), "my vault", "wallet")]).unwrap();
    let data = list(&svm, &user.pubkey(), "");
    let book = Labels::parse(&data).unwrap();
    assert_eq!(book.find(&spec_address(&user.pubkey())).map(|(_, entry)| entry.label()), Some(Ok("my vault")));

    let organization = Organization::create(&mut svm, "chewing.glass").unwrap();
    let refused =
        add(&mut svm, &organization.authority, &organization.address, "tokens", &[entry(&other, "my vault", "wallet")])
            .unwrap_err();
    assert!(refused.is(RegistryError::BadLabel), "{refused}");
}

/// Only the bunker PDA of the create key signs `label_bunker_vault`, by CPI from the bunker's `open`.
/// A direct call has no such signature, and another signer fails the seeds.
#[test]
fn label_bunker_vault_takes_only_the_bunkers_signature() {
    use anchor_lang::InstructionData;

    let mut svm = svm().unwrap();
    let payer = funded(&mut svm, SOL).unwrap();
    let impostor = funded(&mut svm, SOL).unwrap();
    let create_key = Address::new_unique();
    let bunker = Address::find_program_address(&[bunker::BUNKER_SEED, create_key.as_ref()], &bunker::ID).0;
    let vault = Address::find_program_address(&[bunker::VAULT_SEED, bunker.as_ref(), &[0]], &bunker::ID).0;
    let book = Address::new_from_array(registry_client::labels_address(&spec_address(&vault), "").unwrap().0);
    let call = |signer: Address, signs: bool| Instruction {
        program_id: registry::ID,
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta { pubkey: signer, is_signer: signs, is_writable: false },
            AccountMeta::new_readonly(vault, false),
            AccountMeta::new(book, false),
            AccountMeta::new_readonly(anchor_lang::system_program::ID, false),
        ],
        data: registry::instruction::LabelBunkerVault {
            args: registry::LabelBunkerVaultArgs { create_key, vault_index: 0 },
        }
        .data(),
    };

    let unsigned = send(&mut svm, &[call(bunker, false)], &[&payer]).unwrap_err();
    assert!(unsigned.error.contains("MissingRequiredSignature"), "{unsigned}");
    let refused = send(&mut svm, &[call(impostor.pubkey(), true)], &[&payer, &impostor]).unwrap_err();
    assert!(refused.error.contains("InvalidSeeds"), "{refused}");
    assert!(svm.get_account(&book).is_none());
}
