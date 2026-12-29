use std::io::Write as _;
use std::path::PathBuf;

use base64::Engine as _;
use serde_json::{json, Value};

use super::*;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn address(text: &str) -> Address {
    from_base58(text).unwrap()
}

/// An Anchor IDL account that holds `idl`, as `anchor idl init` writes it.
fn anchor_account(idl: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(idl).unwrap();
    let stored = encoder.finish().unwrap();
    let length = u32::try_from(stored.len()).unwrap().to_le_bytes();

    [[0u8; 40].as_slice(), &length, &stored].concat()
}

#[test]
fn the_idl_accounts_are_at_the_addresses_that_hold_them_on_mainnet() {
    let squads = address("SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf");
    let ore_stake = address("stakecNP3FpiExZPCgZfqRgumVzi6dNqnfrjwXyTgeH");

    assert_eq!(anchor_idl_address(&squads), Ok(address("6i4UjrDtkc7dqEmCyNDRfoxnAhDKSrY92u96Z74nRFdX")));
    assert_eq!(metadata_address(&ore_stake), Ok(address("2nB5QpAVwNEMX71oDNzcL2UxYsyAaEobcsJ1dSFfzy9n")));
}

#[test]
fn a_recorded_program_metadata_account_holds_the_vendored_idl() {
    let recorded = std::fs::read_to_string(root().join("fixtures/drift/oreStake.metadata.base64")).unwrap();
    let data = base64::engine::general_purpose::STANDARD.decode(recorded.trim()).unwrap();
    let idl = onchain_idl(Some(&data), None).unwrap().unwrap();
    let source: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("definitions/ore.com/idls/fetched/oreStake/source.json")).unwrap(),
    )
    .unwrap();
    let digest: String = Sha256::digest(&idl).iter().map(|byte| format!("{byte:02x}")).collect();

    assert_eq!(source["sha256"], digest);
}

#[test]
fn an_onchain_idl_that_changes_an_account_role_changes_its_documents() {
    let tree = Tree::read(&root().join("definitions")).unwrap();
    let catalog = compile_tree(&tree).catalog;
    let snapshots = snapshot_values(&tree);
    let path = root().join("definitions/solana.org/programs/registry/program.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let file = ProgramFile::read(&path, &text).unwrap();
    let idl = file.idls.iter().find(|idl| idl.name == "registry").unwrap();
    let vendored = std::fs::read(root().join("definitions/solana.org/idls/built/registry/idl.json")).unwrap();

    let same = onchain_idl(None, Some(&anchor_account(&vendored))).unwrap().unwrap();
    assert_eq!(file.drift(idl, &same, &catalog, &snapshots), Drift::Current);

    let mut changed: Value = serde_json::from_slice(&vendored).unwrap();
    let set_config = changed["instructions"].as_array_mut().unwrap().iter_mut().find(|ix| ix["name"] == "set_config");
    set_config.unwrap()["accounts"][0]["writable"] = json!(false);
    let changed = serde_json::to_vec(&changed).unwrap();

    assert_eq!(
        file.drift(idl, &changed, &catalog, &snapshots),
        Drift::Changed(vec![
            "solana.org/intents.registry.setAdmin".into(),
            "solana.org/intents.registry.setOrganizationsGated".into()
        ])
    );
}

#[test]
fn a_legacy_idl_does_not_lower() {
    assert!(parses(r#"{ "version": "0.1.0", "name": "legacy", "instructions": [] }"#).is_err());
}

#[test]
fn an_idl_from_a_published_file_has_no_onchain_origin() {
    let origin = |program: &str, name: &str| {
        let path = root().join(format!("definitions/{program}/program.json"));
        let text = std::fs::read_to_string(&path).unwrap();
        let file = ProgramFile::read(&path, &text).unwrap();
        file.idls.into_iter().find(|idl| idl.name == name).unwrap().origin
    };

    assert!(
        matches!(origin("chewing.glass/programs/pumpFun", "pumpFun"), IdlOrigin::Published(url) if url.contains("pump-fun/pump-public-docs"))
    );
    assert_eq!(origin("solana.org/programs/squads", "squads"), IdlOrigin::Onchain);
    assert_eq!(origin("solana.org/programs/registry", "registry"), IdlOrigin::Onchain);
}
