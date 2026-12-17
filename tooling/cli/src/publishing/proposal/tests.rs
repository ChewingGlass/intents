use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;

use super::*;
use crate::lint::compile_tree;
use crate::tree::Tree;

const WRITER: Address = Address([1; 32]);
const MEMBER: Address = Address([3; 32]);
const MULTISIG: Address = Address([4; 32]);

fn registry_idl() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../definitions/chewing.glass/programs/registry/idl.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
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

#[test]
fn the_landing_proposes_the_stage_and_both_flips_as_vault_transactions() {
    let tree = Tree::read(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../definitions")).unwrap();
    let compiled = compile_tree(&tree);
    let id = Id { organization: "chewing.glass".into(), name: "splToken.transfer".into() };
    let next = compiled.catalog.implementations().find(|implementation| implementation.id == id).unwrap().version;
    let vault = intents_squads::vault_address(&MULTISIG).unwrap();
    let accounts = HashMap::new();
    let sync = Sync {
        catalog: &compiled.catalog,
        organizations: &[],
        indexes: &[],
        lists: &[],
        accounts: &accounts,
        writer: WRITER,
        authority: vault,
        organization: None,
    };
    let change = Change {
        id: id.to_string(),
        head: Some("1.0.0".into()),
        next: next.to_string(),
        interface: Some("chewing.glass/token.transfer".into()),
    };
    let landing = LandingVault { multisig: MULTISIG, member: MEMBER, first_index: 7, upgrade: None };

    let proposals = sync.landing_proposals(&[change], &landing).unwrap();
    let idl = registry_idl();
    let names = |phase: &Phase| phase.inner.iter().map(|instruction| idl_name(&idl, instruction)).collect::<Vec<_>>();

    assert!(proposals.writes.iter().all(|write| idl_name(&idl, write) == "write_buffer"));
    let [stage, first, second] = proposals.phases.as_slice() else { panic!("three phases") };
    assert_eq!(
        (stage.name, stage.index, names(stage)),
        ("stage", 7, vec!["update_approvals".to_owned(), "publish".into()])
    );
    assert_eq!((first.name, first.index, names(first)), ("transaction1", 8, vec!["unapprove".to_owned()]));
    assert_eq!(
        (second.name, second.index, names(second)),
        ("transaction2", 9, vec!["update_index".to_owned(), "approve".into(), "update_approvals".into()])
    );
    assert!(proposals
        .phases
        .iter()
        .all(|phase| phase.proposal.iter().all(|outer| outer.program == intents_squads::SQUADS_PROGRAM)));
    assert!(first.inner.first().unwrap().data.ends_with(&[1, 1, 0, 0, 0, 0, 0]));
}
