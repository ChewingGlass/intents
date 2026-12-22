//! `intents set-scope-defaults`: writes the scope defaults of a cluster to the registry. The
//! registry copies them into the own scope of each new Vector wallet. Only the registry admin
//! writes them, and the command writes only when the stored rules differ.

use std::path::PathBuf;

use intents_client::json::base58;
use intents_client::{Client, Signer as _};
use intents_registry_client::{self as registry};
use intents_spec::chain::cluster::Cluster;
use intents_spec::registry::scope::ScopeDefaults;
use intents_spec::Address;

use crate::args::{keypair, rpc_url};
use crate::lint::Outcome;
use crate::registry::{instruction, send};

/// The seconds that a signed text stays valid under a new wallet's scope.
const MAXIMUM_AGE: u32 = 300;

#[derive(clap::Args)]
pub struct ScopeDefaultsArgs {
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,

    /// The registry admin. It signs and pays.
    #[arg(long)]
    keypair: PathBuf,

    #[arg(long, value_parser = cluster)]
    cluster: Cluster,
}

fn cluster(name: &str) -> Result<Cluster, String> {
    Cluster::from_name(name).ok_or_else(|| format!("`{name}` is not localnet, devnet or mainnet"))
}

/// Writes the defaults when the stored age or rules differ from the cluster's. A second run changes nothing.
pub fn run(args: &ScopeDefaultsArgs) -> Result<Outcome, String> {
    let client = Client::new(&args.rpc);
    let defaults = registry::scope_defaults_address().map_err(|error| error.to_string())?;
    let stored = client.accounts(&[defaults]).map_err(|error| error.to_string())?.into_iter().next().flatten();

    if let Some(account) = &stored {
        if account.owner != registry::REGISTRY_PROGRAM {
            return Err(format!("the registry does not own {}", base58(&defaults)));
        }

        if matches_cluster(&account.data, args.cluster)? {
            println!("The {} scope defaults {} are current.", args.cluster.name(), base58(&defaults));

            return Ok(Outcome::Clean);
        }
    }

    let admin = keypair(&args.keypair)?;
    let written = registry::set_scope_defaults(
        &Address(admin.pubkey().to_bytes()),
        MAXIMUM_AGE,
        args.cluster.scope_default_rules(),
    )
    .map_err(|error| error.to_string())?;

    send(&client, &admin, vec![instruction(&written)])?;
    println!("Wrote the {} scope defaults {}.", args.cluster.name(), base58(&defaults));

    Ok(Outcome::Clean)
}

/// Whether `data` holds the default age and exactly the cluster's rules.
fn matches_cluster(data: &[u8], cluster: Cluster) -> Result<bool, String> {
    let defaults = ScopeDefaults::parse(data).map_err(|error| error.to_string())?;
    let mut rules = defaults
        .entries
        .iter()
        .map(|entry| entry.rule().map(|rule| (rule, entry.limit_count)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    rules.sort_unstable();
    let mut expected: Vec<_> = cluster.scope_default_rules().iter().map(|rule| (*rule, 0)).collect();
    expected.sort_unstable();

    Ok(defaults.header.maximum_age.get() == MAXIMUM_AGE && rules == expected)
}

#[cfg(test)]
mod tests {
    use bytemuck::{bytes_of, Zeroable};
    use intents_spec::registry::scope::{
        ScopeDefaultsHeader, ScopeEntry, SCOPE_DEFAULTS_DISCRIMINATOR, SCOPE_DEFAULTS_VERSION,
    };
    use intents_spec::wire::{PodU32, Reserved};

    use super::*;

    fn stored(cluster: Cluster, maximum_age: u32) -> Vec<u8> {
        let rules = cluster.scope_default_rules();
        let header = ScopeDefaultsHeader {
            version: SCOPE_DEFAULTS_VERSION,
            reserved: Reserved::ZERO,
            maximum_age: PodU32::new(maximum_age),
        };
        let count = u32::try_from(rules.len()).unwrap();
        let entries = rules.iter().map(|rule| {
            let mut entry = ScopeEntry::zeroed();
            entry.rule.get_mut(..rule.len()).unwrap().copy_from_slice(rule.as_bytes());
            entry.rule_len = u8::try_from(rule.len()).unwrap();

            bytes_of(&entry).to_vec()
        });

        [SCOPE_DEFAULTS_DISCRIMINATOR.to_vec(), bytes_of(&header).to_vec(), count.to_le_bytes().to_vec()]
            .into_iter()
            .chain(entries)
            .flatten()
            .collect()
    }

    #[test]
    fn defaults_with_the_cluster_contents_match() {
        for cluster in [Cluster::Localnet, Cluster::Devnet, Cluster::Mainnet] {
            assert_eq!(matches_cluster(&stored(cluster, MAXIMUM_AGE), cluster), Ok(true));
        }
    }

    #[test]
    fn defaults_with_another_age_or_rules_do_not_match() {
        assert_eq!(matches_cluster(&stored(Cluster::Devnet, 120), Cluster::Devnet), Ok(false));
        assert_eq!(matches_cluster(&stored(Cluster::Mainnet, MAXIMUM_AGE), Cluster::Devnet), Ok(false));
    }

    #[test]
    fn the_set_instruction_names_the_admin_and_the_defaults() {
        let admin = Address([4; 32]);
        let written =
            registry::set_scope_defaults(&admin, MAXIMUM_AGE, Cluster::Mainnet.scope_default_rules()).unwrap();

        assert_eq!(written.accounts.get(1).map(|meta| meta.address), Some(admin));
        assert_eq!(written.accounts.get(2).map(|meta| meta.address), registry::scope_defaults_address().ok());
    }
}
