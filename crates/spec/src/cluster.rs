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

/// `devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE`. The development upgrade authority.
const DEVNET_DEFAULT_SCOPE_CREATOR: Address = Address([
    9, 99, 203, 56, 23, 154, 176, 145, 103, 37, 30, 204, 59, 91, 171, 118, 12, 219, 34, 104, 16, 37, 0, 19, 53, 45,
    194, 149, 71, 10, 248, 235,
]);
/// The public key of the Ed25519 seed `sha256("sdp-intents localnet default scope creator")`. Anyone can derive
/// the key, so it serves a local validator only.
const LOCALNET_DEFAULT_SCOPE_CREATOR: Address = Address([
    15, 37, 148, 150, 183, 2, 113, 23, 114, 206, 192, 205, 33, 185, 95, 111, 193, 71, 138, 39, 17, 220, 45, 193, 6,
    162, 194, 212, 132, 184, 166, 243,
]);
/// The registry scope account of the devnet creator at index 0.
const DEVNET_DEFAULT_SCOPE: Address = Address([
    19, 175, 219, 67, 192, 48, 112, 216, 55, 109, 44, 188, 185, 80, 157, 39, 83, 207, 199, 28, 207, 120, 83, 89, 164,
    107, 183, 254, 148, 66, 134, 14,
]);
/// The registry scope account of the localnet creator at index 0.
const LOCALNET_DEFAULT_SCOPE: Address = Address([
    233, 106, 242, 79, 118, 68, 169, 158, 3, 143, 67, 140, 121, 38, 124, 88, 57, 109, 64, 247, 68, 216, 42, 93, 33,
    132, 224, 141, 53, 6, 178, 208,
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

    /// The key that creates the default scope. Mainnet needs its own creator before launch.
    pub const fn default_scope_creator(self) -> Address {
        match self {
            Self::Localnet => LOCALNET_DEFAULT_SCOPE_CREATOR,
            Self::Devnet | Self::Mainnet => DEVNET_DEFAULT_SCOPE_CREATOR,
        }
    }

    pub const fn default_scope_index(self) -> u16 {
        0
    }

    /// The scope of a Vector wallet whose identity holds zero scope bytes. It is frozen and has no authority.
    pub const fn default_scope(self) -> Address {
        match self {
            Self::Localnet => LOCALNET_DEFAULT_SCOPE,
            Self::Devnet | Self::Mainnet => DEVNET_DEFAULT_SCOPE,
        }
    }

    /// The rules of the default scope.
    pub const fn default_scope_rules(self) -> &'static [&'static str] {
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
    use crate::scope::SCOPE_SEED;

    #[test]
    fn each_cluster_name_parses_back() {
        for cluster in [Cluster::Localnet, Cluster::Devnet, Cluster::Mainnet] {
            assert_eq!(Cluster::from_name(cluster.name()), Some(cluster));
        }

        assert_eq!(Cluster::from_name("testnet"), None);
    }

    #[test]
    fn each_default_scope_is_the_registry_account_of_its_creator() {
        let registry = solana_address::Address::from_str_const("RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky");

        for cluster in [Cluster::Localnet, Cluster::Devnet, Cluster::Mainnet] {
            let creator = cluster.default_scope_creator().0;
            let index = cluster.default_scope_index().to_le_bytes();
            let (derived, _) =
                solana_address::Address::find_program_address(&[SCOPE_SEED, &creator, &index], &registry);

            assert_eq!(cluster.default_scope().0, derived.to_bytes(), "{}", cluster.name());
        }
    }

    #[test]
    fn the_default_scopes_are_pinned() {
        let text = |address: Address| solana_address::Address::new_from_array(address.0).to_string();

        assert_eq!(text(Cluster::Devnet.default_scope_creator()), "devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE");
        assert_eq!(text(Cluster::Mainnet.default_scope_creator()), "devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE");
        assert_eq!(text(Cluster::Localnet.default_scope_creator()), "228MQQPXSiNy9oEkjcCSDvh3D2ixZjdrADELcRRyHzBk");
        assert_eq!(text(Cluster::Devnet.default_scope()), "2KrGvtXAh3zTZrsSWNKzugM6zjP2WykVLnt7EGBPR4zR");
        assert_eq!(text(Cluster::Mainnet.default_scope()), "2KrGvtXAh3zTZrsSWNKzugM6zjP2WykVLnt7EGBPR4zR");
        assert_eq!(text(Cluster::Localnet.default_scope()), "GiAaW91DMFmvwoWyGzEGQHCVjQ9RUUfV5XhUT9gxDqBV");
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
