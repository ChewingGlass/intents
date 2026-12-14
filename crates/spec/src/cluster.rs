//! The clusters that have a name. An implementation names its cluster by genesis hash, and a message names
//! it by its name, or by the hash when it has none. A program and an offchain reader use the same
//! table, so both map a name and a hash the same way.

use crate::Address;

/// `5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d`.
pub const MAINNET: Address = Address([
    69, 41, 105, 152, 166, 248, 226, 167, 132, 219, 93, 159, 149, 225, 143, 194, 63, 112, 68, 26, 16, 57, 68, 104, 1,
    8, 152, 121, 176, 140, 126, 240,
]);
/// `EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG`.
pub const DEVNET: Address = Address([
    206, 89, 219, 80, 128, 252, 44, 109, 59, 207, 124, 169, 7, 18, 211, 194, 229, 230, 194, 143, 39, 240, 223, 187,
    153, 83, 189, 176, 137, 76, 3, 171,
]);
/// `4uhcVJyU9pJkvQyS88uRDiswHXSCkY3zQawwpjk2NsNY`.
pub const TESTNET: Address = Address([
    58, 19, 46, 206, 16, 48, 94, 193, 131, 7, 37, 80, 47, 162, 183, 231, 235, 129, 87, 233, 18, 61, 76, 31, 101, 74,
    113, 120, 113, 97, 220, 33,
]);

/// A cluster that a Vector build serves. Each variant has one Vector program address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cluster {
    /// A local validator. It uses the mainnet Vector address.
    Localnet,
    Devnet,
    Mainnet,
}

/// `AoigpuRz2TBSP2jPUPTWvxsdY9i5DMqM1GhB3vyrSWPU`. The Blueshift Vector build on devnet.
const DEVNET_VECTOR: Address = Address([
    145, 177, 8, 232, 243, 92, 214, 22, 190, 218, 141, 73, 105, 102, 180, 72, 93, 174, 71, 21, 131, 69, 136, 227, 18,
    106, 162, 174, 237, 232, 65, 99,
]);
/// `vectorcLBXJ2TuoKuUygkEi6FWqvBnbHDEDWoYamfjV`.
const MAINNET_VECTOR: Address = Address([
    13, 190, 81, 146, 252, 136, 151, 53, 110, 147, 206, 66, 76, 46, 96, 191, 209, 36, 87, 185, 188, 141, 73, 26, 141,
    182, 156, 106, 26, 67, 39, 72,
]);

impl Cluster {
    /// The address of the Vector program on this cluster.
    pub const fn vector(self) -> Address {
        match self {
            Self::Devnet => DEVNET_VECTOR,
            Self::Localnet | Self::Mainnet => MAINNET_VECTOR,
        }
    }

    /// The name that the signed text shows after `Network:`.
    pub const fn network(self) -> &'static str {
        match self {
            Self::Localnet => "localnet",
            Self::Devnet => "Devnet",
            Self::Mainnet => "Mainnet",
        }
    }

    /// The name that a build or a flag uses.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Localnet => "localnet",
            Self::Devnet => "devnet",
            Self::Mainnet => "mainnet",
        }
    }

    /// The rules that the registry admin writes to the scope defaults. Each new wallet scope starts with them.
    pub const fn scope_default_rules(self) -> &'static [&'static str] {
        match self {
            Self::Localnet | Self::Devnet => &["org:solana.org", "org:chewing.glass"],
            Self::Mainnet => &["org:solana.org"],
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Localnet, Self::Devnet, Self::Mainnet].into_iter().find(|cluster| cluster.name() == name)
    }
}

#[cfg(not(target_os = "solana"))]
const NAMED: [(&str, Address); 3] = [("mainnet", MAINNET), ("devnet", DEVNET), ("testnet", TESTNET)];

/// The name of the cluster with this genesis hash, when it has one.
#[cfg(not(target_os = "solana"))]
pub fn name(genesis_hash: &Address) -> Option<&'static str> {
    NAMED.iter().find(|(_, hash)| hash == genesis_hash).map(|(name, _)| *name)
}

/// The name of each cluster that has one.
#[cfg(not(target_os = "solana"))]
pub fn names() -> impl Iterator<Item = &'static str> {
    NAMED.iter().map(|(name, _)| *name)
}

/// The genesis hash of the cluster with this name.
#[cfg(not(target_os = "solana"))]
pub fn genesis_hash(name: &str) -> Option<Address> {
    NAMED.iter().find(|(named, _)| *named == name).map(|(_, hash)| *hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cluster_name_parses_back() {
        for cluster in [Cluster::Localnet, Cluster::Devnet, Cluster::Mainnet] {
            assert_eq!(Cluster::from_name(cluster.name()), Some(cluster));
        }

        assert_eq!(Cluster::from_name("testnet"), None);
    }

    #[test]
    fn each_name_maps_to_its_hash_and_back() {
        for (named, hash) in NAMED {
            assert_eq!(genesis_hash(named), Some(hash));
            assert_eq!(name(&hash), Some(named));
        }

        assert_eq!(name(&Address([1; 32])), None);
        assert_eq!(genesis_hash("localnet"), None);
    }
}
