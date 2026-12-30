use std::collections::HashMap;
use std::path::PathBuf;

use base64::Engine as _;
use serde_json::Value;

use intents_client::json::from_base58;
use intents_compiler::Catalog;
use intents_planner::Account;

use super::*;
use crate::lint::compile_tree;
use crate::tree::Tree;

const WRITER: Address = Address([1; 32]);
const MEMBER: Address = Address([3; 32]);
const MULTISIG: Address = Address([4; 32]);

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalog() -> Catalog {
    compile_tree(&Tree::read(&root().join("definitions")).unwrap()).catalog
}

fn registry_idl() -> Value {
    let path = root().join("definitions/solana.org/idls/built/registry/idl.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn base64(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(text.trim()).unwrap()
}

/// The registry accounts that `fixtures/landing/registry.json` recorded on devnet.
fn recorded_registry() -> HashMap<Address, Account> {
    let fixture: Value =
        serde_json::from_str(&std::fs::read_to_string(root().join("fixtures/landing/registry.json")).unwrap()).unwrap();
    let account = |value: &Value| Account {
        owner: from_base58(value["owner"].as_str().unwrap()).unwrap(),
        lamports: value["lamports"].as_u64().unwrap(),
        data: base64(value["data"].as_str().unwrap()),
    };

    fixture["accounts"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(address, value)| (from_base58(address).unwrap(), account(value)))
        .collect()
}

/// The IDL name of a registry instruction, after a check that its account count fits the IDL.
fn idl_name(idl: &Value, instruction: &Instruction) -> String {
    let found = idl["instructions"].as_array().unwrap().iter().find(|candidate| {
        let discriminator: Vec<u8> = candidate["discriminator"]
            .as_array()
            .unwrap()
            .iter()
            .map(|byte| u8::try_from(byte.as_u64().unwrap()).unwrap())
            .collect();
        instruction.data.starts_with(&discriminator)
    });
    let found = found.unwrap();
    assert_eq!(found["accounts"].as_array().unwrap().len(), instruction.accounts.len(), "{}", found["name"]);

    found["name"].as_str().unwrap().to_owned()
}

fn sync<'s>(catalog: &'s Catalog, accounts: &'s HashMap<Address, Account>) -> PublishPlan<'s> {
    PublishPlan {
        catalog,
        organizations: &[],
        retired: &[],
        indexes: &[],
        lists: &[],
        accounts,
        writer: WRITER,
        authority: intents_squads::vault_address(&MULTISIG).unwrap(),
        organization: None,
    }
}

/// A change of the implementation `id` from `1.0.0` to its version in the tree.
fn change_to_current(catalog: &Catalog, id: &str, interface: &str) -> Change {
    let id = Id::parse(id).unwrap();
    let next = catalog.implementations().find(|implementation| implementation.id == id).unwrap().version;

    Change { id: id.to_string(), head: Some("1.0.0".into()), next: next.to_string(), interface: Some(interface.into()) }
}

#[test]
fn the_landing_proposes_the_stage_and_the_flip_as_vault_transactions() {
    let catalog = catalog();
    let accounts = HashMap::new();
    let change = change_to_current(&catalog, "solana.org/splToken.transfer", "solana.org/token.transfer");
    let landing = LandingVault { multisig: MULTISIG, member: MEMBER, first_index: 7, upgrade: None };

    let proposals = sync(&catalog, &accounts).landing_proposals(&[change], &landing).unwrap();
    let idl = registry_idl();
    let names = |phase: &Phase| phase.inner.iter().map(|instruction| idl_name(&idl, instruction)).collect::<Vec<_>>();

    assert!(proposals.writes.iter().all(|write| idl_name(&idl, write) == "write_buffer"));
    let [stage, flip] = proposals.phases.as_slice() else { panic!("two phases") };
    assert_eq!(
        (stage.name, stage.index, names(stage)),
        (PhaseName::Stage, 7, vec!["update_approvals".to_owned(), "publish".into()])
    );
    assert_eq!(
        (flip.name, flip.index, names(flip)),
        (
            PhaseName::Flip,
            8,
            ["unapprove_version", "update_index", "approve", "update_approvals"].map(str::to_owned).to_vec()
        )
    );
    assert!(proposals
        .phases
        .iter()
        .all(|phase| phase.proposal.iter().all(|outer| outer.program == intents_squads::SQUADS_PROGRAM)));
    assert_eq!(flip.inner.first().unwrap().data.get(8..), Some(&[1, 0, 0, 0, 0, 0][..]));
}

/// The recorded account is a devnet document, whose cluster differs from the tree's.
#[test]
fn the_landing_refuses_a_version_that_the_registry_holds_with_other_bytes() {
    let catalog = catalog();
    let changes = [
        change_to_current(&catalog, "chewing.glass/marinade.liquid.value", "solana.org/stake.liquid.value"),
        change_to_current(&catalog, "solana.org/splToken.transfer", "solana.org/token.transfer"),
    ];
    let landing = LandingVault { multisig: MULTISIG, member: MEMBER, first_index: 0, upgrade: None };
    let idl = registry_idl();
    let publishes = |accounts: &HashMap<Address, Account>| {
        let proposals = sync(&catalog, accounts).landing_proposals(&changes, &landing)?;
        let stage = proposals.phases.into_iter().filter(|phase| phase.name == PhaseName::Stage);
        Ok::<_, crate::error::CliError>(
            stage.flat_map(|phase| phase.inner).filter(|inner| idl_name(&idl, inner) == "publish").count(),
        )
    };

    // The recording holds the bytes of 1.0.3. The tree's version takes them, so the registry holds
    // other bytes at the version that the landing publishes.
    let marinade = &changes[0];
    let id = Id::parse(&marinade.id).unwrap();
    let version = intents_compiler::parse_version(&marinade.next).unwrap();
    let held = recorded_registry().into_values().next().unwrap();
    let at = place(DocumentKind::Implementation, &id, &version).unwrap().version;

    assert_eq!(publishes(&HashMap::new()), Ok(2));
    assert_eq!(
        publishes(&HashMap::from([(at, held)])),
        Err(format!(
            "the registry holds another document at chewing.glass/marinade.liquid.value@{version}. Publish a new version."
        )
        .into())
    );
}

#[test]
fn the_flip_upgrades_and_writes_the_idl_in_the_stored_format_after_the_refusals() {
    let catalog = catalog();
    let accounts = HashMap::new();
    let program = from_base58("stakecNP3FpiExZPCgZfqRgumVzi6dNqnfrjwXyTgeH").unwrap();
    let recorded = base64(&std::fs::read_to_string(root().join("fixtures/drift/oreStake.metadata.base64")).unwrap());
    let idl_format = StoredFormat::read(&program, &recorded).unwrap();
    let idl_rent = IdlRent { rent_to_add: 0, returns_spare_rent: false };
    let upgrade =
        ProgramUpgrade { program, buffer: Address([5; 32]), idl_buffer: Address([6; 32]), idl_format, idl_rent };
    let landing = LandingVault { multisig: MULTISIG, member: MEMBER, first_index: 0, upgrade: Some(upgrade) };
    let change = change_to_current(&catalog, "solana.org/splToken.transfer", "solana.org/token.transfer");

    let proposals = sync(&catalog, &accounts).landing_proposals(&[change], &landing).unwrap();
    let flip = proposals.phases.iter().find(|phase| phase.name == PhaseName::Flip).unwrap();
    let [unapprove_version, loader_upgrade, set_data, set_head, approve, policy] = flip.inner.as_slice() else {
        panic!("six instructions")
    };
    let metadata = crate::commands::drift::metadata_address(&program).unwrap();

    let idl = registry_idl();
    assert_eq!(idl_name(&idl, unapprove_version), "unapprove_version");
    assert_eq!(
        [set_head, approve, policy].map(|instruction| idl_name(&idl, instruction)),
        ["update_index", "approve", "update_approvals"]
    );
    assert_eq!(loader_upgrade.program, UPGRADEABLE_LOADER);
    assert_eq!(set_data.program, PROGRAM_METADATA);
    assert_eq!(set_data.data, [&[SET_DATA][..], &recorded[83..86], &[DIRECT]].concat());
    assert_eq!(set_data.accounts.first().map(|meta| meta.address), Some(metadata));
    assert!(StoredFormat::read(&Address([7; 32]), &recorded).is_err());
}

/// The Rent sysvar's data at the rate of mainnet before SIMD-0194.
fn rent_sysvar() -> Vec<u8> {
    [&3_480u64.to_le_bytes()[..], &2f64.to_le_bytes(), &[50]].concat()
}

/// A metadata account that holds `idl_len` bytes and the rent of them, and a buffer of `buffer_len`
/// bytes after its header.
fn idl_rent(idl_len: usize, buffer_len: usize) -> Result<IdlRent, CliError> {
    let data = vec![0; METADATA_HEADER.checked_add(idl_len).unwrap()];
    let lamports = intents_engine::rent_exempt_minimum(&rent_sysvar(), u64::try_from(data.len()).unwrap()).unwrap();
    let metadata = Account { owner: PROGRAM_METADATA, lamports, data };

    IdlRent::read(&metadata, &vec![1; METADATA_HEADER.checked_add(buffer_len).unwrap()], &rent_sysvar())
}

#[test]
fn a_larger_idl_takes_the_rent_of_its_growth_and_a_smaller_one_returns_its_spare_rent() {
    assert_eq!(idl_rent(3, 1_003), Ok(IdlRent { rent_to_add: 6_960_000, returns_spare_rent: false }));
    assert_eq!(idl_rent(3, 3), Ok(IdlRent { rent_to_add: 0, returns_spare_rent: false }));
    assert_eq!(idl_rent(3, 1), Ok(IdlRent { rent_to_add: 0, returns_spare_rent: true }));
    assert_eq!(idl_rent(3, MAX_GROWTH.checked_add(3).unwrap()).map(|rent| rent.rent_to_add), Ok(71_270_400));
}

#[test]
fn an_empty_idl_and_a_growth_past_the_realloc_limit_are_refused() {
    assert!(idl_rent(3, 0).is_err());
    assert!(idl_rent(3, MAX_GROWTH.checked_add(4).unwrap()).unwrap_err().to_string().contains("extend"));
}

/// The vault adds the rent of a larger IDL before `SetData`, and takes back spare rent after it.
#[test]
fn the_flip_funds_a_larger_idl_and_trims_a_smaller_one() {
    let catalog = catalog();
    let accounts = HashMap::new();
    let program = from_base58("stakecNP3FpiExZPCgZfqRgumVzi6dNqnfrjwXyTgeH").unwrap();
    let recorded = base64(&std::fs::read_to_string(root().join("fixtures/drift/oreStake.metadata.base64")).unwrap());
    let idl_format = StoredFormat::read(&program, &recorded).unwrap();
    let metadata = crate::commands::drift::metadata_address(&program).unwrap();
    let change = change_to_current(&catalog, "solana.org/splToken.transfer", "solana.org/token.transfer");
    let flip = |idl_rent: IdlRent| {
        let upgrade =
            ProgramUpgrade { program, buffer: Address([5; 32]), idl_buffer: Address([6; 32]), idl_format, idl_rent };
        let landing = LandingVault { multisig: MULTISIG, member: MEMBER, first_index: 0, upgrade: Some(upgrade) };
        let proposals = sync(&catalog, &accounts).landing_proposals(std::slice::from_ref(&change), &landing).unwrap();

        proposals.phases.into_iter().find(|phase| phase.name == PhaseName::Flip).unwrap().inner
    };

    let funded = flip(IdlRent { rent_to_add: 6_960_000, returns_spare_rent: false });
    let [_, _, fund, set_data, ..] = funded.as_slice() else { panic!("a fund before the set") };
    assert_eq!(fund.program, SYSTEM_PROGRAM);
    assert_eq!(fund.data, [&2u32.to_le_bytes()[..], &6_960_000u64.to_le_bytes()].concat());
    assert_eq!(fund.accounts.get(1).map(|meta| meta.address), Some(metadata));
    assert_eq!(set_data.data.first(), Some(&SET_DATA));

    let trimmed = flip(IdlRent { rent_to_add: 0, returns_spare_rent: true });
    let [_, _, set_data, trim, ..] = trimmed.as_slice() else { panic!("a trim after the set") };
    assert_eq!(set_data.data.first(), Some(&SET_DATA));
    assert_eq!((trim.program, trim.data.as_slice()), (PROGRAM_METADATA, &[TRIM][..]));
    assert_eq!(trim.accounts.get(4).map(|meta| meta.address), Some(intents_squads::vault_address(&MULTISIG).unwrap()));
}

/// Changes of `solana.org` implementations of `solana.org` interfaces, from `1.0.0`.
fn changes(catalog: &Catalog, count: usize) -> Vec<Change> {
    catalog
        .implementations()
        .filter(|implementation| implementation.id.organization == "solana.org")
        .filter_map(|implementation| {
            let interface = catalog.interfaces().find(|interface| {
                interface.id.organization == "solana.org"
                    && interface.id.name_hash() == implementation.implements.name_hash
            })?;
            Some(change_to_current(catalog, &implementation.id.to_string(), &interface.id.to_string()))
        })
        .take(count)
        .collect()
}

fn fits(phase: &Phase) -> bool {
    let transaction =
        VaultTransaction { multisig: &MULTISIG, index: phase.index, proposer: &MEMBER, instructions: &phase.inner };
    transaction.exceeded_limit().unwrap().is_none()
}

#[test]
fn a_stage_over_the_v1_limits_splits_and_each_part_turns_the_policies_off_first() {
    let catalog = catalog();
    let accounts = HashMap::new();
    let changes = changes(&catalog, 12);
    let landing = LandingVault { multisig: MULTISIG, member: MEMBER, first_index: 3, upgrade: None };

    let proposals = sync(&catalog, &accounts).landing_proposals(&changes, &landing).unwrap();
    let idl = registry_idl();
    let names = |phase: &Phase| phase.inner.iter().map(|instruction| idl_name(&idl, instruction)).collect::<Vec<_>>();
    let (stages, flips): (Vec<&Phase>, Vec<&Phase>) =
        proposals.phases.iter().partition(|phase| phase.name == PhaseName::Stage);
    let policies = names(stages.first().unwrap()).iter().take_while(|name| *name == "update_approvals").count();
    let flip = names(flips.first().unwrap());
    let count = |name: &str| flip.iter().filter(|each| *each == name).count();

    assert_eq!(changes.len(), 12);
    assert!(stages.len() > 1, "{} stage transactions", stages.len());
    assert!(policies > 0);
    assert!(stages.iter().all(|stage| names(stage)[..policies].iter().all(|name| name == "update_approvals")));
    assert_eq!(flips.len(), 1);
    assert_eq!((count("unapprove_version"), count("update_index"), count("approve")), (12, 12, 12));
    let indexes: Vec<u64> = proposals.phases.iter().map(|phase| phase.index).collect();
    assert_eq!(indexes, (3..).take(proposals.phases.len()).collect::<Vec<_>>());
    assert!(proposals.phases.iter().all(fits));
}

#[test]
fn a_flip_over_the_v1_limits_is_refused() {
    let catalog = catalog();
    let accounts = HashMap::new();
    let landing = LandingVault { multisig: MULTISIG, member: MEMBER, first_index: 0, upgrade: None };

    let refused = sync(&catalog, &accounts).landing_proposals(&changes(&catalog, 40), &landing).err().unwrap();

    assert!(refused.to_string().starts_with("the flip must be one vault transaction, and the "), "{refused}");
}
