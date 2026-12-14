//! `sdp-intents create-default-scope`: creates the default scope of a cluster in the registry. A
//! Vector wallet whose identity holds zero scope bytes runs under it. The scope is frozen and has
//! no authority, so the rules it holds when the command creates it are final.

use std::path::PathBuf;

use sha2::{Digest as _, Sha256};

use sdp_intents_client::json::base58;
use sdp_intents_client::{Client, Keypair, Signer as _};
use sdp_intents_planner::{AccountMeta, Instruction, Transaction};
use sdp_intents_registry_client::{instruction_discriminator, REGISTRY_PROGRAM};
use sdp_intents_spec::cluster::Cluster;
use sdp_intents_spec::scope::{Scope, ScopeLock};
use sdp_intents_spec::{AccountRole, Address};

use crate::args::{keypair, rpc_url};
use crate::lint::Outcome;
use crate::registry::REGISTRY_BUDGET;

/// The seed of the localnet creator. Anyone can derive the key, so it serves a local validator only.
const LOCALNET_CREATOR_SEED: &[u8] = b"sdp-intents localnet default scope creator";
/// The seconds that a signed text stays valid under the default scope.
const MAXIMUM_AGE: u32 = 300;
/// What the localnet creator receives to pay the rent of the scope.
const LOCALNET_CREATOR_FUNDING: u64 = 50_000_000;
const SYSTEM_TRANSFER: [u8; 4] = [2, 0, 0, 0];

#[derive(clap::Args)]
pub struct DefaultScopeArgs {
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,

    /// Pays the fee. On devnet and mainnet it must be the key of the cluster's default scope creator.
    #[arg(long)]
    keypair: PathBuf,

    #[arg(long, value_parser = cluster)]
    cluster: Cluster,
}

fn cluster(name: &str) -> Result<Cluster, String> {
    Cluster::from_name(name).ok_or_else(|| format!("`{name}` is not localnet, devnet or mainnet"))
}

/// Creates the default scope once. When it exists with the cluster's contents, prints that and
/// changes nothing, so a deploy script can run again. When it exists with other contents, fails.
pub fn run(args: &DefaultScopeArgs) -> Result<Outcome, String> {
    let client = Client::new(&args.rpc);
    let scope = args.cluster.default_scope();
    let existing = client.accounts(&[scope]).map_err(|error| error.to_string())?.into_iter().next().flatten();

    if let Some(account) = existing {
        if account.owner != REGISTRY_PROGRAM {
            return Err(format!("the registry does not own {}", base58(&scope)));
        }

        check_contents(&account.data, args.cluster)?;
        println!("The {} default scope {} exists.", args.cluster.name(), base58(&scope));

        return Ok(Outcome::Clean);
    }

    let payer = keypair(&args.keypair)?;
    let creator = creator(args.cluster, &payer)?;
    let instructions = create_instructions(args.cluster, &Address(payer.pubkey().to_bytes()));
    let transaction = Transaction {
        fee_payer: Address(payer.pubkey().to_bytes()),
        instructions,
        budget: REGISTRY_BUDGET,
        priority_fee_lamports: 0,
    };
    let signers: Vec<&Keypair> = if creator.pubkey() == payer.pubkey() { vec![&payer] } else { vec![&payer, &creator] };
    client.send(&transaction, &signers).map_err(|error| error.to_string())?;
    println!("Created the {} default scope {}.", args.cluster.name(), base58(&scope));

    Ok(Outcome::Clean)
}

/// The key that creates the scope: derived from the seed on localnet, else the payer, which must be the creator.
fn creator(cluster: Cluster, payer: &Keypair) -> Result<Keypair, String> {
    if cluster == Cluster::Localnet {
        return Ok(localnet_creator());
    }

    if Address(payer.pubkey().to_bytes()) != cluster.default_scope_creator() {
        return Err(format!(
            "the {} default scope creator is {}",
            cluster.name(),
            base58(&cluster.default_scope_creator())
        ));
    }

    Ok(payer.insecure_clone())
}

fn localnet_creator() -> Keypair {
    Keypair::new_from_array(Sha256::digest(LOCALNET_CREATOR_SEED).into())
}

fn create_instructions(cluster: Cluster, payer: &Address) -> Vec<Instruction> {
    let creator = cluster.default_scope_creator();
    let funding = (cluster == Cluster::Localnet).then(|| Instruction {
        program: Address::default(),
        accounts: vec![
            AccountMeta { address: *payer, role: AccountRole::WritableSigner },
            AccountMeta { address: creator, role: AccountRole::Writable },
        ],
        data: [&SYSTEM_TRANSFER[..], &LOCALNET_CREATOR_FUNDING.to_le_bytes()].concat(),
    });
    let create = Instruction {
        program: REGISTRY_PROGRAM,
        accounts: vec![
            AccountMeta { address: creator, role: AccountRole::WritableSigner },
            AccountMeta { address: cluster.default_scope(), role: AccountRole::Writable },
            AccountMeta { address: Address::default(), role: AccountRole::Readonly },
        ],
        data: create_data(cluster),
    };

    funding.into_iter().chain([create]).collect()
}

/// The data of `scope_create` for the cluster's default scope: no authority, lock frozen, and one rule per entry.
fn create_data(cluster: Cluster) -> Vec<u8> {
    let rules = cluster.default_scope_rules();
    let count = u32::try_from(rules.len()).unwrap_or(u32::MAX);
    let head = [
        &instruction_discriminator("scope_create")[..],
        &cluster.default_scope_index().to_le_bytes(),
        &Address::default().0,
        &[u8::from(ScopeLock::Frozen)],
        &MAXIMUM_AGE.to_le_bytes(),
        &count.to_le_bytes(),
    ]
    .concat();
    let entries = rules.iter().flat_map(|rule| {
        let length = u32::try_from(rule.len()).unwrap_or(u32::MAX);

        [&length.to_le_bytes()[..], rule.as_bytes(), &[0; 6]].concat()
    });

    head.into_iter().chain(entries).collect()
}

/// Fails unless `data` holds a frozen scope without authority or guard, the default age, and exactly the cluster's rules.
fn check_contents(data: &[u8], cluster: Cluster) -> Result<(), String> {
    let scope = Scope::parse(data).map_err(|error| error.to_string())?;
    let header = scope.header;
    let mut rules =
        scope.entries.iter().map(|entry| entry.rule()).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    rules.sort_unstable();
    let mut expected = cluster.default_scope_rules().to_vec();
    expected.sort_unstable();

    let correct = header.lock() == Ok(ScopeLock::Frozen)
        && header.authority == Address::default()
        && header.guard() == Ok(None)
        && header.maximum_age.get() == MAXIMUM_AGE
        && rules == expected;

    if correct {
        return Ok(());
    }

    Err(format!("the {} default scope exists with other contents", cluster.name()))
}

#[cfg(test)]
mod tests {
    use bytemuck::{bytes_of, Zeroable};
    use sdp_intents_spec::scope::{ScopeEntry, ScopeHeader, SCOPE_DISCRIMINATOR, SCOPE_VERSION};
    use sdp_intents_spec::wire::{PodU16, PodU32};

    use super::*;

    fn stored(cluster: Cluster, authority: Address, maximum_age: u32) -> Vec<u8> {
        let header = ScopeHeader {
            version: SCOPE_VERSION,
            lock: u8::from(ScopeLock::Frozen),
            reserved: [0; 2],
            creator: cluster.default_scope_creator(),
            index: PodU16::new(0),
            authority,
            maximum_age: PodU32::new(maximum_age),
            guard_program: Address::default(),
            guard_config: Address::default(),
            entries: PodU16::new(u16::try_from(cluster.default_scope_rules().len()).unwrap()),
        };
        let entries = cluster.default_scope_rules().iter().map(|rule| {
            let mut entry = ScopeEntry::zeroed();
            entry.rule.get_mut(..rule.len()).unwrap().copy_from_slice(rule.as_bytes());
            entry.rule_len = u8::try_from(rule.len()).unwrap();

            bytes_of(&entry).to_vec()
        });

        [SCOPE_DISCRIMINATOR.to_vec(), bytes_of(&header).to_vec()].into_iter().chain(entries).flatten().collect()
    }

    #[test]
    fn the_localnet_creator_is_the_pinned_address() {
        let creator = localnet_creator();

        assert_eq!(creator.pubkey().to_bytes(), Cluster::Localnet.default_scope_creator().0);
    }

    #[test]
    fn a_scope_with_the_cluster_contents_passes() {
        for cluster in [Cluster::Localnet, Cluster::Devnet, Cluster::Mainnet] {
            assert_eq!(check_contents(&stored(cluster, Address::default(), 300), cluster), Ok(()));
        }
    }

    #[test]
    fn a_scope_with_another_authority_age_or_rules_fails() {
        assert!(check_contents(&stored(Cluster::Devnet, Address([1; 32]), 300), Cluster::Devnet).is_err());
        assert!(check_contents(&stored(Cluster::Devnet, Address::default(), 120), Cluster::Devnet).is_err());
        assert!(check_contents(&stored(Cluster::Mainnet, Address::default(), 300), Cluster::Devnet).is_err());
    }

    #[test]
    fn the_create_data_names_the_frozen_scope_without_an_authority() {
        let data = create_data(Cluster::Mainnet);
        let rule = b"org:solana.org";
        let expected = [
            &instruction_discriminator("scope_create")[..],
            &[0, 0],
            &[0; 32],
            &[2],
            &300u32.to_le_bytes(),
            &1u32.to_le_bytes(),
            &u32::try_from(rule.len()).unwrap().to_le_bytes(),
            rule,
            &[0; 6],
        ]
        .concat();

        assert_eq!(data, expected);
    }
}
