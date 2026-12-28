use super::labels::{list_changes, ListChanges};
use intents_client::json::base58;
use intents_registry_client::{LabelEntry, INDEX_DISCRIMINATOR, VERSION_DOCUMENT_OFFSET};
use intents_spec::builder::pin::{BuilderPin, BuilderPinV1};

use std::path::PathBuf;

use super::*;
use crate::error::CliError;
use crate::lint::{compile_tree, publisher};
use crate::settings::{read_settings, TreeSettings};
use crate::tree::Tree;

const SIGNER: Address = Address([1; 32]);
const VAULT: Address = Address([2; 32]);

fn definitions() -> Tree {
    Tree::read(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../definitions")).unwrap()
}

/// The registry config, gated to `admin` or open.
fn config(admin: Address, gated: bool) -> HashMap<Address, Account> {
    let pause_authority = Address([9; 32]);
    let pause_admin = Address([10; 32]);
    let data =
        [registry::CONFIG_DISCRIMINATOR.as_slice(), &admin.0, &[u8::from(gated)], &pause_authority.0, &pause_admin.0]
            .concat();
    let account = Account { owner: registry::REGISTRY_PROGRAM, lamports: 1, data };

    HashMap::from([(registry::config_address().unwrap(), account)])
}

const DEPLOYMENT_SLOT: u64 = 7;

/// The program data of each pinned builder, deployed at `slot` without an upgrade authority.
fn deployed_builders(catalog: &Catalog, slot: u64) -> HashMap<Address, Account> {
    let data = [&3u32.to_le_bytes()[..], &slot.to_le_bytes(), &[0; 33]].concat();
    let account = Account { owner: registry::UPGRADEABLE_LOADER, lamports: 1, data };

    PublishPlan::builder_addresses(catalog).unwrap().into_iter().map(|address| (address, account.clone())).collect()
}

fn descriptions(tree: &Tree, settings: &TreeSettings) -> Vec<String> {
    let compiled = compile_tree(tree);
    let mut accounts = config(SIGNER, true);
    accounts.extend(deployed_builders(&compiled.catalog, DEPLOYMENT_SLOT));

    let sync = PublishPlan {
        catalog: &compiled.catalog,
        organizations: &settings.organizations,
        retired: &settings.retired,
        indexes: &settings.indexes,
        lists: &[],
        accounts: &accounts,
        writer: SIGNER,
        authority: SIGNER,
        organization: None,
    };

    sync.steps().unwrap().into_iter().map(|step| step.description).collect()
}

fn creator(accounts: &HashMap<Address, Account>, authority: Address) -> Result<StepSigner, CliError> {
    let tree = definitions();
    let compiled = compile_tree(&tree);
    let settings = read_settings(&tree).unwrap();
    let sync = PublishPlan {
        catalog: &compiled.catalog,
        organizations: &settings.organizations,
        retired: &settings.retired,
        indexes: &settings.indexes,
        lists: &[],
        accounts,
        writer: SIGNER,
        authority,
        organization: None,
    };

    sync.organization_creator("chewing.glass")
}

#[test]
fn the_admin_creates_each_organization_while_the_registry_gates_them() {
    assert_eq!(creator(&config(SIGNER, true), VAULT), Ok(StepSigner::Writer));
    assert_eq!(creator(&config(VAULT, true), VAULT), Ok(StepSigner::Authority));
    assert!(creator(&config(Address([3; 32]), true), VAULT)
        .unwrap_err()
        .to_string()
        .contains("only the registry admin"));
    assert_eq!(creator(&config(Address([3; 32]), false), VAULT), Ok(StepSigner::Writer));
    assert!(creator(&HashMap::new(), VAULT).unwrap_err().to_string().contains("no config"));
}

/// An empty registry needs the organizations first, then each interface, then each
/// implementation's version, whose publish creates its index, and the approvals after it.
#[test]
fn plans_an_empty_registry_in_the_order_that_it_accepts() {
    let tree = definitions();
    let steps = descriptions(&tree, &read_settings(&tree).unwrap());
    let position = |text: &str| steps.iter().position(|step| step == text).unwrap();
    let (organizations, rest) = steps.split_at(tree.organizations().len());

    assert!(organizations.iter().all(|step| step.starts_with("create the organization ")));
    assert!(organizations.contains(&"create the organization chewing.glass".to_owned()));
    assert!(!rest.iter().any(|step| step.starts_with("create the organization ")));
    assert!(!rest.iter().any(|step| step.contains(" index ")), "publish creates each index");
    assert!(
        position("publish solana.org/token.transfer@1.1.0")
            < position("publish solana.org/system.token.transfer@1.0.3")
    );

    assert!(
        position("publish solana.org/system.token.transfer@1.0.3")
            < position("approve solana.org/system.token.transfer@1.0.3 for solana.org/token.transfer as solana.org")
    );

    assert!(
        position("publish solana.org/registry.setDefinitionPauseAuthority@2.0.0")
            < position("publish solana.org/intents.registry.setDefinitionPauseAuthority@2.0.0")
    );

    assert!(steps.last().is_some_and(|step| step.starts_with("set the head of ")));
    assert_eq!(steps.iter().collect::<std::collections::HashSet<_>>().len(), steps.len());
}

/// The registry's rule, applied as a sync's steps apply it: each removal, then each add, which
/// fails on a label that another address holds.
fn apply_list(held: &[LabelEntry], changes: &ListChanges) -> Result<Vec<LabelEntry>, CliError> {
    let mut list: Vec<LabelEntry> =
        held.iter().filter(|entry| !changes.removed.contains(&entry.address)).cloned().collect();

    for entry in &changes.added {
        let holders = list.iter().map(|held| (held.address, held.label.as_str()));

        if intents_spec::registry::labels::label_taken(holders, &entry.address, &entry.label) {
            return Err(format!("`{}` is taken", entry.label).into());
        }

        list.retain(|held| held.address != entry.address);
        list.push(entry.clone());
    }

    Ok(list)
}

fn entry(byte: u8, label: &str) -> LabelEntry {
    LabelEntry { address: Address([byte; 32]), label: label.to_owned(), kind: "mint".to_owned() }
}

/// Before the removals took every changed entry, a swap of two labels between addresses that
/// stay in the list failed at its first add.
#[test]
fn a_sync_swaps_two_labels() {
    let held = [entry(1, "USDC"), entry(2, "USDC.e")];
    let wanted = [entry(1, "USDC.e"), entry(2, "USDC")];

    let mut synced = apply_list(&held, &list_changes(&held, &wanted)).unwrap();
    synced.sort_by_key(|entry| entry.address.0);
    assert_eq!(synced, wanted);
}

proptest::proptest! {
    #[test]
    fn a_sync_reaches_any_list_from_any_list(
        held in proptest::collection::btree_map(0u8..8, 0u8..8, 0..8),
        wanted in proptest::collection::btree_map(0u8..8, 0u8..8, 0..8),
    ) {
        let unique = |list: &std::collections::BTreeMap<u8, u8>| {
            let mut seen = std::collections::BTreeSet::new();
            list.iter().filter(|(_, label)| seen.insert(**label)).map(|(address, label)| entry(*address, &label.to_string())).collect::<Vec<_>>()
        };

        let (held, wanted) = (unique(&held), unique(&wanted));

        let mut synced = apply_list(&held, &list_changes(&held, &wanted)).unwrap();
        synced.sort_by_key(|entry| entry.address.0);
        proptest::prop_assert_eq!(synced, wanted);
    }
}

/// Every step before the moves needs the signer to be the authority.
#[test]
fn moves_each_authority_last() {
    let tree = definitions();
    let mut settings = read_settings(&tree).unwrap();
    settings.organizations.push(OrganizationSettings { organization: "chewing.glass".into(), authority: Some(VAULT) });
    settings.indexes.iter_mut().for_each(|index| index.head = None);

    let token_transfer = settings.indexes.iter_mut().find(|index| index.id.name == "token.transfer").unwrap();
    token_transfer.approve_authority = VAULT;
    let steps = descriptions(&tree, &settings);
    let vault = base58(&VAULT);

    let [.., approve_move, organization_move] = steps.as_slice() else { panic!("the plan has no moves") };

    assert_eq!(*approve_move, format!("move the approve authority of solana.org/token.transfer to {vault}"));
    assert_eq!(*organization_move, format!("move the authority of chewing.glass to {vault}"));
}

/// `chewing.glass/test.proposals` at `version`, with the first `outputs` outputs.
fn proposals(version: &str, outputs: usize) -> Catalog {
    let all = [
        r#"{ "name": "indexes", "type": { "array": "u64" } }"#,
        r#"{ "name": "statuses", "type": { "array": "string" } }"#,
    ];
    let outputs = all.get(..outputs).unwrap().join(", ");
    let text = format!(
        r#"{{
            "spec": "intents@1", "kind": "interface", "id": "chewing.glass/test.proposals", "version": "{version}",
            "read": true, "inputs": [{{ "name": "multisig", "type": "address" }}], "outputs": [{outputs}],
            "display": "Open proposals of {{inputs.multisig}}", "postConditions": []
        }}"#
    );
    let mut catalog = Catalog::default().with_publisher("chewing.glass", publisher("chewing.glass"));
    catalog.compile_interface(&text).unwrap();

    catalog
}

fn registry_account(data: Vec<u8>) -> Account {
    Account { owner: registry::REGISTRY_PROGRAM, lamports: 1, data }
}

/// An interface index, in the layout that the registry writes, that holds `version` live.
fn held_index(version: &SemverV1) -> Vec<u8> {
    let version = [version.major.0, version.minor.0, version.patch.0].concat();
    let fixed = [
        &INDEX_DISCRIMINATOR[..],
        &[u8::from(DocumentKind::Interface)],
        &[0; 32 * 5],
        &[0, 1],
        &version,
        &1u32.to_le_bytes(),
        &[0; 1 + 32 + 8 + 1],
        &25u32.to_le_bytes(),
    ]
    .concat();

    [fixed, version, 7u64.to_le_bytes().to_vec(), vec![0, 0, 1], 7u64.to_le_bytes().to_vec()].concat()
}

fn sync_of<'s>(catalog: &'s Catalog, accounts: &'s HashMap<Address, Account>) -> PublishPlan<'s> {
    PublishPlan {
        catalog,
        organizations: &[],
        retired: &[],
        indexes: &[],
        lists: &[],
        accounts,
        writer: SIGNER,
        authority: SIGNER,
        organization: None,
    }
}

/// The registry holds 1.0.0 with one output. Its version account is read in the second batch, and
/// `publish` refuses a 1.1.0 that adds an output, so the plan has no step to send.
#[test]
fn the_plan_refuses_a_minor_version_that_adds_an_output() {
    let held = proposals("1.0.0", 1);
    let held = held.interfaces().next().unwrap();
    let at = place(DocumentKind::Interface, &held.id, &held.version).unwrap();
    let mut accounts = config(SIGNER, true);
    accounts.insert(at.index, registry_account(held_index(&held.version)));

    let adds_an_output = proposals("1.1.0", 2);
    assert_eq!(PublishPlan::neighbour_addresses(&adds_an_output, &accounts), Ok(vec![at.version]));

    let version_account = [&[0; VERSION_DOCUMENT_OFFSET], held.bytes.as_slice()].concat();
    accounts.insert(at.version, registry_account(version_account));
    let error = sync_of(&adds_an_output, &accounts).steps().err().unwrap();

    assert!(error.to_string().contains("refused: publish chewing.glass/test.proposals@1.1.0: IncompatibleVersion: against 1.0.0, the outputs changed"), "{error}");

    let same_outputs = proposals("1.1.0", 1);
    let steps = sync_of(&same_outputs, &accounts).steps().unwrap();
    assert!(steps.iter().any(|step| step.description == "publish chewing.glass/test.proposals@1.1.0"));
}

/// The registry holds 1.0.0, which its publisher removed. The plan reads no account for it, and
/// `publish` refuses the version beside it.
#[test]
fn the_plan_refuses_an_interface_version_beside_a_removed_one() {
    let tree = proposals("1.1.0", 1);
    let interface = tree.interfaces().next().unwrap();
    let at = place(DocumentKind::Interface, &interface.id, &interface.version).unwrap();
    let mut index = held_index(&SemverV1 { major: 1.into(), minor: 0.into(), patch: 0.into() });
    let removed = index.len() - 10;
    index[removed] = 1;
    let mut accounts = config(SIGNER, true);
    accounts.insert(at.index, registry_account(index));

    let error = sync_of(&tree, &accounts).steps().err().unwrap();

    assert_eq!(PublishPlan::neighbour_addresses(&tree, &accounts), Ok(vec![]));
    assert!(
        error.to_string().contains("@1.1.0: VersionRemoved: the registry removed 1.0.0, the version beside it"),
        "{error}"
    );
}

/// The registry holds 1.2.0, which another checkout published, so a tree at 1.1.0 plans nothing.
#[test]
fn the_plan_refuses_a_stale_version_lock() {
    let tree = proposals("1.1.0", 1);
    let held = SemverV1 { major: 1.into(), minor: 2.into(), patch: 0.into() };
    let interface = tree.interfaces().next().unwrap();
    let at = place(DocumentKind::Interface, &interface.id, &interface.version).unwrap();
    let mut accounts = config(SIGNER, true);
    accounts.insert(at.index, registry_account(held_index(&held)));

    let error = sync_of(&tree, &accounts).steps().err().unwrap();

    assert!(error.to_string().starts_with("versions.lock.json is stale"), "{error}");
    assert!(error.to_string().contains("chewing.glass/test.proposals: the registry holds 1.2.0"), "{error}");
}

/// An approval of a version that `intents compile` bumped approves the bumped version.
#[test]
fn an_approval_names_the_computed_version() {
    let tree = definitions();
    let compiled = compile_tree(&tree);
    let id = Id { organization: "solana.org".into(), name: "splToken.transfer".into() };
    let current = compiled.catalog.implementations().find(|implementation| implementation.id == id).unwrap().version;
    let earlier = SemverV1 { major: current.major, minor: 0.into(), patch: 0.into() };
    let approved = crate::settings::ApprovedImplementation::new(id, vec![earlier]);

    assert_eq!(approved.current_versions(&compiled.catalog), [current]);
}

/// `solana.org/multisig.execute` against a registry that holds the version of
/// `squads.v4.execute` with a pin at `pinned`, or with none, and a builder deployed at slot 7.
fn execute_pin_steps(pinned: Option<u64>) -> Result<Vec<String>, CliError> {
    let tree = definitions();
    let compiled = compile_tree(&tree);
    let settings = read_settings(&tree).unwrap();
    let id = |name: &str| Id { organization: "solana.org".into(), name: name.into() };
    let execute = id("squads.v4.execute");
    let version =
        compiled.catalog.implementations().find(|implementation| implementation.id == execute).unwrap().version;
    let pin = pinned.map(|deployment_slot| {
        let program = intents_client::json::from_base58("Sqbdxhm8iPDKepzu9rwNCFLevBeZjB1oSDZhFouLYBr").unwrap();

        BuilderPinV1::new(version, BuilderPin { program, deployment_slot })
    });

    let mut accounts = deployed_builders(&compiled.catalog, DEPLOYMENT_SLOT);
    let mut index = held_index(&version);
    index[INDEX_DISCRIMINATOR.len()] = u8::from(DocumentKind::Implementation);
    index.extend(pin.iter().flat_map(bytemuck::bytes_of));
    accounts.insert(index_of(DocumentKind::Implementation, &execute).unwrap(), registry_account(index));

    let sync = PublishPlan { indexes: &settings.indexes, ..sync_of(&compiled.catalog, &accounts) };
    let steps = sync.builder_pin_steps(&id("multisig.execute"))?;

    Ok(steps.into_iter().map(|step| step.description).collect())
}

#[test]
fn an_approved_direct_version_pins_its_deployed_builder_once() {
    let [step] = &execute_pin_steps(None).unwrap()[..] else { panic!("the plan has no single pin") };

    assert!(step.starts_with("pin the builder Sqbdxhm8iPDKepzu9rwNCFLevBeZjB1oSDZhFouLYBr of "), "{step}");
    assert!(step.ends_with(" at slot 7"), "{step}");
    assert_eq!(execute_pin_steps(Some(DEPLOYMENT_SLOT)), Ok(Vec::new()));
}

/// The registry keeps a pin forever, so the plan names the way out.
#[test]
fn a_builder_that_was_deployed_again_needs_a_new_version() {
    let error = execute_pin_steps(Some(DEPLOYMENT_SLOT - 1)).unwrap_err();

    assert!(error.to_string().contains("at slot 6, and the cluster runs the deployment of slot 7"), "{error}");
}

/// The registry refuses a direct call of a builder that no pin names.
#[test]
fn the_plan_pins_each_direct_builder_after_its_approval() {
    let tree = definitions();
    let steps = descriptions(&tree, &read_settings(&tree).unwrap());
    let position = |start: &str, name: &str| {
        steps.iter().position(|step| step.starts_with(start) && step.contains(&format!("/{name}@"))).unwrap()
    };

    for name in ["squads.v4.execute", "squads.v4.executeBatch"] {
        assert!(position("approve ", name) < position("pin the builder ", name));
    }

    assert_eq!(steps.iter().filter(|step| step.starts_with("pin the builder ")).count(), 2);
}

/// The approve authority of the interface's organization approves an implementation of another
/// organization, and the step names both.
#[test]
fn the_organization_of_the_interface_approves_an_implementation_of_another_organization() {
    let tree = definitions();
    let steps = descriptions(&tree, &read_settings(&tree).unwrap());
    let cross = |step: &&String| {
        step.starts_with("approve chewing.glass/metaplex.tokenMetadata.metadata@")
            && step.ends_with(" for solana.org/token.metadata as solana.org")
    };

    assert_eq!(steps.iter().filter(cross).count(), 1, "{steps:#?}");
}

/// A run that publishes only the interface's organization leaves out the approval of a version that
/// the registry does not hold, because the approval needs that version.
#[test]
fn a_run_of_one_organization_does_not_approve_a_version_that_it_does_not_publish() {
    let tree = definitions();
    let compiled = compile_tree(&tree);
    let settings = read_settings(&tree).unwrap();
    let mut accounts = config(SIGNER, true);
    accounts.extend(deployed_builders(&compiled.catalog, DEPLOYMENT_SLOT));
    let sync = PublishPlan {
        indexes: &settings.indexes,
        organization: Some("solana.org"),
        ..sync_of(&compiled.catalog, &accounts)
    };
    let steps: Vec<String> = sync.steps().unwrap().into_iter().map(|step| step.description).collect();

    assert!(steps.iter().any(|step| step.starts_with("approve solana.org/system.token.transfer@")));
    assert!(!steps.iter().any(|step| step.starts_with("approve chewing.glass/")), "{steps:#?}");
}

/// The registry links an implementation index to the interface index of its first version, so the
/// plan refuses a version that implements another interface under the same name.
#[test]
fn the_plan_refuses_an_implementation_whose_index_links_another_interface() {
    let tree = definitions();
    let compiled = compile_tree(&tree);
    let id = Id { organization: "chewing.glass".into(), name: "kamino.vault.deposit".into() };
    let mut index = held_index(&SemverV1 { major: 1.into(), minor: 0.into(), patch: 6.into() });
    index[INDEX_DISCRIMINATOR.len()] = u8::from(DocumentKind::Implementation);
    let mut accounts = config(SIGNER, true);
    accounts.insert(index_of(DocumentKind::Implementation, &id).unwrap(), registry_account(index));

    let error = sync_of(&compiled.catalog, &accounts).steps().err().unwrap().to_string();

    assert!(error.contains("refused: publish chewing.glass/kamino.vault.deposit@1.1.0: WrongAccount"), "{error}");
}
