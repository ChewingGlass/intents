//! The facts of a builder program for its owner: the last deploy, the upgrade authority, the hash of
//! the deployed executable, and the verified-build status of that hash. They are information only.
//! No plan, refusal or scope decision reads them, and a read that fails gives fewer facts, never an
//! error.

use serde::Serialize;
use sha2::{Digest, Sha256};

use intents_chain::{CachedRpc, Freshness};
use intents_client::json::base58;
use intents_registry_client::builder_program_data_address;
use intents_spec::chain::loader::{program_data_authority, program_data_slot, LOADER};
use intents_spec::Address;

use crate::verified_builds::{VerifiedBuild, VerifiedBuilds};

/// The upgradeable loader's metadata at the start of a program data account: the variant, the slot,
/// and the optional authority.
const PROGRAM_DATA_HEADER: usize = 45;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BuilderProgram {
    pub program: String,
    /// `None` when the program has no program data of the upgradeable loader, or it did not load.
    pub deployment: Option<Deployment>,
    pub verified_build: VerifiedBuild,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    pub program_data: String,
    pub deploy_slot: u64,
    pub upgrade: Upgrade,
    /// The lowercase hex SHA-256 of the executable, as `solana-verify get-program-hash` prints it.
    pub executable_hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Upgrade {
    Upgradeable { authority: String },
    Immutable,
}

/// The SHA-256 of a program's executable, as `solana-verify get-program-hash` computes it: the
/// program data after its 45-byte header, without its trailing zero bytes, in lowercase hex. See
/// `get_binary_hash` and `get_program_hash` in
/// <https://github.com/solana-foundation/solana-verifiable-build/blob/master/src/main.rs>.
pub fn executable_hash(program_data: &[u8]) -> Option<String> {
    let executable = program_data.get(PROGRAM_DATA_HEADER..)?;
    let end = executable.iter().rposition(|byte| *byte != 0).map_or(0, |last| last.saturating_add(1));
    let digest = Sha256::digest(executable.get(..end)?);

    Some(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The deployment that a program data account states, or `None` for another account.
pub fn deployment(program_data: &Address, owner: &Address, data: &[u8]) -> Option<Deployment> {
    if *owner != LOADER {
        return None;
    }

    let upgrade = match program_data_authority(data) {
        Some(authority) => Upgrade::Upgradeable { authority: base58(&Address(*authority)) },
        None => Upgrade::Immutable,
    };

    Some(Deployment {
        program_data: base58(program_data),
        deploy_slot: program_data_slot(data)?,
        upgrade,
        executable_hash: executable_hash(data)?,
    })
}

/// Reads builder facts from the cache, and their verified-build status from the verification service.
pub(crate) struct BuilderFacts<'s> {
    pub(crate) chain: &'s CachedRpc,
    pub(crate) builds: &'s VerifiedBuilds,
}

impl BuilderFacts<'_> {
    pub(crate) async fn read(&self, program: &Address) -> BuilderProgram {
        let deployment = self.deployment(program).await;
        let verified_build = match &deployment {
            Some(deployment) => self.builds.status(program, deployment).await,
            None => VerifiedBuild::not_checked("the program has no program data to hash"),
        };

        BuilderProgram { program: base58(program), deployment, verified_build }
    }

    async fn deployment(&self, program: &Address) -> Option<Deployment> {
        let address = builder_program_data_address(program).ok()?;
        let account = self.chain.account(&address, Freshness::Live).await.ok()??;

        deployment(&address, &account.owner, &account.data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intents_spec::chain::loader::PROGRAM_DATA;

    /// A program data account whose executable is `fixtures/executable.so`, with trailing zeros as
    /// the loader leaves them after a smaller deploy.
    fn program_data(authority: Option<[u8; 32]>) -> Vec<u8> {
        let slot = 538_000_123_u64.to_le_bytes();
        let authority = authority.map_or([0; 33], |key| {
            let mut tagged = [1; 33];
            tagged[1..].copy_from_slice(&key);
            tagged
        });
        let executable = include_bytes!("../../fixtures/executable.so");

        [&PROGRAM_DATA.to_le_bytes()[..], &slot, &authority, executable, &[0; 300]].concat()
    }

    /// `solana-verify get-executable-hash tooling/service/fixtures/executable.so` prints this hash.
    /// It trims the file's trailing zeros as the program hash does.
    const FIXTURE_HASH: &str = "ab1e43a70c1c80d1292b19bb56b8ef6994a33ce5f8f3e0e0efa6d69422bff61d";

    #[test]
    fn the_executable_hash_is_the_hash_that_solana_verify_prints() {
        assert_eq!(executable_hash(&program_data(None)).as_deref(), Some(FIXTURE_HASH));
        assert_eq!(executable_hash(&program_data(None)[..44]), None);
    }

    #[test]
    fn a_program_data_states_its_slot_its_authority_and_its_hash() {
        let address = Address([4; 32]);
        let upgradeable = deployment(&address, &LOADER, &program_data(Some([9; 32]))).unwrap();

        assert_eq!(upgradeable.deploy_slot, 538_000_123);
        assert_eq!(upgradeable.upgrade, Upgrade::Upgradeable { authority: base58(&Address([9; 32])) });
        assert_eq!(upgradeable.executable_hash, FIXTURE_HASH);
        assert_eq!(deployment(&address, &LOADER, &program_data(None)).unwrap().upgrade, Upgrade::Immutable);
        assert_eq!(deployment(&address, &Address([1; 32]), &program_data(None)), None);
    }

    #[tokio::test]
    async fn the_facts_are_the_json_that_a_version_and_a_preview_hold() {
        use base64::Engine as _;
        use solana_rpc_client_api::request::RpcRequest;

        let data = base64::engine::general_purpose::STANDARD.encode(program_data(Some([9; 32])));
        let account = serde_json::json!({
            "lamports": 1,
            "data": [data, "base64"],
            "owner": base58(&LOADER),
            "executable": false,
            "rentEpoch": 0,
        });
        let answer = serde_json::json!({ "context": { "slot": 5 }, "value": [account] });
        let service = crate::tests::service_with([(RpcRequest::GetMultipleAccounts, answer)].into_iter().collect());
        let program = Address([3; 32]);
        let facts = BuilderFacts { chain: &service.chain, builds: &service.verified_builds }.read(&program).await;
        let program_data = builder_program_data_address(&program).unwrap();

        assert_eq!(
            serde_json::to_value(facts).unwrap(),
            serde_json::json!({
                "program": base58(&program),
                "deployment": {
                    "programData": base58(&program_data),
                    "deploySlot": 538_000_123,
                    "upgrade": { "kind": "upgradeable", "authority": base58(&Address([9; 32])) },
                    "executableHash": FIXTURE_HASH,
                },
                "verifiedBuild": { "status": "notChecked", "reason": "this cluster has no verification service" },
            })
        );
    }
}
