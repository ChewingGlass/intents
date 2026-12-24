use sha2::{Digest, Sha256};
use solana_address::Address as SolanaAddress;

use intents_owner_schemes::Scheme;
use intents_planner::{AccountMeta, Instruction};
use intents_registry_client::{find_program_address, own_scope_address};
use intents_spec::chain::cluster::Cluster;
use intents_spec::registry::scope::{GuardTarget, GUARD_COUNTER_SEED};
use intents_spec::{AccountRole, Address};
use intents_vector_text::identity::{VectorIdentityTail, VECTOR_IDENTITY_TAIL_LEN};
use intents_vector_text::vector::IDENTITY_OFFSET;

pub const MAINNET_VECTOR: Address = Cluster::Mainnet.vector();
const ED25519: Address =
    Address(SolanaAddress::from_str_const("3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM").to_bytes());
const ML_DSA_44: Address =
    Address(SolanaAddress::from_str_const("AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa").to_bytes());
const VECTOR_SEED: &[u8] = b"vector";
/// What one `Initialize` appends at most, as the verifier returns it, and how far one instruction grows an account.
const EXPAND_LEN: usize = 1_024;
const MAX_ACCOUNT_GROWTH: usize = 10_240;
/// A nonce account holds its nonce, its Vector account and the slot that created it.
const NONCE_ACCOUNT_LEN: usize = 72;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorPrograms {
    pub core: Address,
    pub ed25519: Address,
    pub mldsa44: Address,
}

impl VectorPrograms {
    pub fn for_cluster(cluster: Cluster) -> Self {
        Self { core: cluster.vector(), ed25519: ED25519, mldsa44: ML_DSA_44 }
    }

    pub fn verifier(self, scheme: Scheme) -> Address {
        match scheme {
            Scheme::Ed25519 => self.ed25519,
            Scheme::MlDsa44 => self.mldsa44,
        }
    }

    /// The scheme of the owners of `verifier`, if it is a verifier of these programs.
    pub fn scheme(self, verifier: &Address) -> Option<Scheme> {
        Scheme::ALL.into_iter().find(|scheme| self.verifier(*scheme) == *verifier)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorAddresses {
    pub vector: Address,
    pub system: Address,
}

pub fn derive_wallet(
    core: &Address,
    verifier: &Address,
    key: &[u8],
    tail: VectorIdentityTail,
) -> Result<VectorAddresses, String> {
    let identity = identity_bytes(key, tail);
    let seed: [u8; 32] = Sha256::new().chain_update(verifier.0).chain_update(&identity).finalize().into();
    let vector = find_program_address(&[VECTOR_SEED, &seed], core).map_err(crate::text)?;
    let system = find_program_address(&[&vector.0], core).map_err(crate::text)?;

    Ok(VectorAddresses { vector, system })
}

pub fn pause_address(verifier: &Address) -> Result<Address, String> {
    find_program_address(&[b"pause"], verifier).map_err(crate::text)
}

/// The signature buffer of a verifier that reads its signature from an account. Only `writer` writes it.
pub fn signature_buffer(verifier: &Address, writer: &Address) -> Result<Address, String> {
    find_program_address(&[b"signature", &writer.0], verifier).map_err(crate::text)
}

/// A guard of a scope, and the counter that it keeps for one wallet under that scope.
#[derive(Clone, Copy, Debug)]
pub struct GuardAccounts {
    pub program: Address,
    pub config: Address,
    pub counter: Address,
}

impl GuardAccounts {
    pub fn derive(target: GuardTarget, scope: &Address, wallet: &Address) -> Result<Self, String> {
        let counter =
            find_program_address(&[GUARD_COUNTER_SEED, &scope.0, &wallet.0], &target.program).map_err(crate::text)?;

        Ok(Self { program: target.program, config: target.config, counter })
    }
}

/// The pause is the verifier's Anchor account `PauseV1`: an 8-byte discriminator, the version, the
/// slot at which the last pause ends, two keys and 6 reserved bytes.
const PAUSE_DISCRIMINATOR: [u8; 8] = [22, 85, 66, 63, 210, 12, 140, 102];
const PAUSE_VERSION: u8 = 1;
const PAUSE_LEN: usize = 87;
const PAUSE_KEYS_LEN: usize = 64;

/// Whether the pause account `data` of a verifier holds a pause at `slot`, or `None` for another
/// account. It refuses what the chain's `PauseV1::paused_until` refuses: another version, or
/// reserved bytes that are not zero.
pub fn verifier_paused(data: &[u8], slot: u64) -> Option<bool> {
    let (discriminator, fields) = data.split_first_chunk::<8>()?;
    let (&[version], fields) = fields.split_first_chunk::<1>()?;
    let (paused_until, rest) = fields.split_first_chunk::<8>()?;
    let reserved = rest.get(PAUSE_KEYS_LEN..)?;
    let is_pause = data.len() == PAUSE_LEN
        && discriminator == &PAUSE_DISCRIMINATOR
        && version == PAUSE_VERSION
        && reserved.iter().all(|byte| *byte == 0);

    is_pause.then(|| slot < u64::from_le_bytes(*paused_until))
}

pub fn initialize(
    programs: VectorPrograms,
    verifier: Address,
    payer: Address,
    key: &[u8],
    tail: VectorIdentityTail,
) -> Result<Instruction, String> {
    if programs.scheme(&verifier).map(Scheme::key_len) != Some(key.len()) {
        return Err("the owner key has the wrong length for the verifier".into());
    }

    let wallet = derive_wallet(&programs.core, &verifier, key, tail)?;
    Ok(Instruction {
        program: programs.core,
        accounts: vec![
            AccountMeta { address: payer, role: AccountRole::WritableSigner },
            AccountMeta { address: wallet.vector, role: AccountRole::Writable },
            AccountMeta { address: Address::default(), role: AccountRole::Readonly },
            AccountMeta { address: verifier, role: AccountRole::Readonly },
        ],
        data: [&[2], identity_bytes(key, tail).as_slice()].concat(),
    })
}

/// The `Initialize` instructions in order. The first writes the identity. Each later one only
/// expands the key, because one instruction grows an account by a limited length. An Ed25519 key
/// needs the first only.
pub fn initialize_steps(
    programs: VectorPrograms,
    verifier: Address,
    payer: Address,
    key: &[u8],
    tail: VectorIdentityTail,
) -> Result<Vec<Instruction>, String> {
    let first = initialize(programs, verifier, payer, key, tail)?;
    let added = programs.scheme(&verifier).map_or(0, Scheme::added_len);
    let mut later = first.clone();
    later.data.truncate(1);

    let whole = [IDENTITY_OFFSET, key.len(), VECTOR_IDENTITY_TAIL_LEN, added].into_iter().sum::<usize>();
    let mut len = IDENTITY_OFFSET.saturating_add(first.data.len().saturating_sub(1));
    let mut limit = MAX_ACCOUNT_GROWTH;
    let mut steps = vec![first];
    loop {
        while len.saturating_add(EXPAND_LEN) <= limit {
            if len == whole {
                return Ok(steps);
            }

            len = whole.min(len.saturating_add(EXPAND_LEN));
        }

        limit = len.saturating_add(MAX_ACCOUNT_GROWTH);
        steps.push(later.clone());
    }
}

fn identity_bytes(key: &[u8], tail: VectorIdentityTail) -> Vec<u8> {
    [key, &tail.bytes()].concat()
}

#[derive(Clone, Copy, Debug)]
pub struct VectorWallet<'a> {
    pub addresses: VectorAddresses,
    pub verifier: Address,
    /// The scheme of the owner, which the verifier selects.
    pub scheme: Scheme,
    pub key: &'a [u8],
    pub tail: VectorIdentityTail,
    pub nonce: [u8; 32],
}

impl<'a> VectorWallet<'a> {
    pub fn read(programs: VectorPrograms, address: Address, owner: Address, data: &'a [u8]) -> Result<Self, String> {
        if owner != programs.core {
            return Err("the account is not owned by Vector".into());
        }

        let (header, identity) = data.split_first_chunk::<IDENTITY_OFFSET>().ok_or("short Vector account")?;
        let nonce = read32(header, 0)?;
        let seed = read32(header, 32)?;
        let verifier = Address(read32(header, 64)?);
        let scheme = programs.scheme(&verifier).ok_or("unsupported Vector verifier")?;
        let key_len = scheme.key_len();
        let bump = header.get(104).ok_or("missing Vector bump")?;
        let system_bump = header.get(105).ok_or("missing system bump")?;
        let stored_len = header.get(106..108).and_then(|bytes| bytes.try_into().ok()).map(u16::from_le_bytes);
        let expected_len = key_len.checked_add(VECTOR_IDENTITY_TAIL_LEN).and_then(|n| u16::try_from(n).ok());
        if nonce == [0; 32] || stored_len != expected_len {
            return Err("the Vector identity has not finished opening".into());
        }

        if pda(&[VECTOR_SEED, &seed, &[*bump]], &programs.core)? != address {
            return Err("the stored Vector seed does not derive this account".into());
        }

        let system = pda(&[&address.0, &[*system_bump]], &programs.core)?;
        let (key, tail) = identity.split_at_checked(key_len).ok_or("missing Vector identity")?;
        let tail = tail.first_chunk::<VECTOR_IDENTITY_TAIL_LEN>().ok_or("missing wallet scope and index")?;
        let tail = VectorIdentityTail::parse(tail).map_err(crate::text)?;

        Ok(Self { addresses: VectorAddresses { vector: address, system }, verifier, scheme, key, tail, nonce })
    }

    /// The nonce that a text of `lane`, or of the main nonce, names.
    pub fn effective_nonce(&self, lane: Option<&VectorLane>) -> [u8; 32] {
        match lane {
            Some(lane) => Sha256::new().chain_update(lane.nonce).chain_update(self.nonce).finalize().into(),
            None => self.nonce,
        }
    }

    /// The own scope of the system wallet. It governs the wallet, or names the scope that does.
    pub fn scope_address(&self) -> Result<Address, String> {
        own_scope_address(&self.addresses.system).map_err(crate::text)
    }

    pub fn migrated(&self, core: &Address) -> Result<bool, String> {
        Ok(derive_wallet(core, &self.verifier, self.key, self.tail)?.vector != self.addresses.vector)
    }
}

/// A Vector nonce account of one wallet, and its stored nonce.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorLane {
    pub address: Address,
    pub nonce: [u8; 32],
}

impl VectorLane {
    pub fn read(
        programs: VectorPrograms,
        address: Address,
        owner: Address,
        data: &[u8],
        wallet: &Address,
    ) -> Result<Self, String> {
        if owner != programs.core || data.len() != NONCE_ACCOUNT_LEN {
            return Err("not a Vector nonce account".into());
        }

        if read32(data, 32)? != wallet.0 {
            return Err("the nonce account belongs to another Vector account".into());
        }

        Ok(Self { address, nonce: read32(data, 0)? })
    }
}

fn read32(data: &[u8], at: usize) -> Result<[u8; 32], String> {
    data.get(at..).and_then(|tail| tail.first_chunk().copied()).ok_or_else(|| "short Vector header".into())
}

fn pda(seeds: &[&[u8]], core: &Address) -> Result<Address, String> {
    SolanaAddress::create_program_address(seeds, &SolanaAddress::new_from_array(core.0))
        .map(|address| Address(address.to_bytes()))
        .map_err(crate::text)
}

#[cfg(test)]
mod tests {
    use intents_vector_text::identity::VectorScope;

    use super::*;

    const TAIL: VectorIdentityTail = VectorIdentityTail { scope: VectorScope::Own, index: 0 };

    #[test]
    fn the_devnet_definitions_name_the_devnet_vector_address() {
        let definitions = include_str!("../../../../../devnet/definitions.mjs");
        let (_, after_mainnet) = definitions.split_once("\"vectorcLBXJ2TuoKuUygkEi6FWqvBnbHDEDWoYamfjV\", \"").unwrap();
        let (devnet, _) = after_mainnet.split_once('"').unwrap();

        assert_eq!(SolanaAddress::from_str_const(devnet).to_bytes(), Cluster::Devnet.vector().0);
    }

    fn pause(version: u8, paused_until: u64, reserved: u8) -> Vec<u8> {
        let fields =
            core::iter::once(version).chain(paused_until.to_le_bytes()).chain([7; PAUSE_KEYS_LEN]).chain([reserved; 6]);

        PAUSE_DISCRIMINATOR.into_iter().chain(fields).collect()
    }

    #[test]
    fn the_pause_discriminator_is_anchors_of_pause_v1() {
        let digest = Sha256::digest(b"account:PauseV1");

        assert_eq!(digest.get(..8), Some(&PAUSE_DISCRIMINATOR[..]));
    }

    #[test]
    fn a_pause_reads_only_where_the_chain_reads_it() {
        assert_eq!(verifier_paused(&pause(1, 0, 0), 10), Some(false));
        assert_eq!(verifier_paused(&pause(1, 11, 0), 10), Some(true));
        assert_eq!(verifier_paused(&pause(1, 10, 0), 10), Some(false));
        assert_eq!(verifier_paused(&pause(2, 0, 0), 10), None);
        assert_eq!(verifier_paused(&pause(1, 0, 1), 10), None);

        let other_account = [[0; 8].as_slice(), &pause(1, 0, 0)[8..]].concat();
        assert_eq!(verifier_paused(&other_account, 10), None);
        assert_eq!(verifier_paused(&[pause(1, 0, 0), vec![0]].concat(), 10), None);
        assert_eq!(verifier_paused(&pause(1, 0, 0)[..PAUSE_LEN - 1], 10), None);
    }

    #[test]
    fn an_ed25519_wallet_opens_in_one_instruction() {
        let programs = VectorPrograms::for_cluster(Cluster::Localnet);
        let steps = initialize_steps(programs, programs.ed25519, Address([1; 32]), &[7; 32], TAIL).unwrap();

        assert_eq!(steps.len(), 1);
    }

    #[test]
    fn an_ml_dsa_44_wallet_expands_its_key_in_two_more_instructions() {
        let programs = VectorPrograms::for_cluster(Cluster::Localnet);
        let steps = initialize_steps(programs, programs.mldsa44, Address([1; 32]), &[7; 1_312], TAIL).unwrap();
        let lengths: Vec<_> = steps.iter().map(|step| step.data.len()).collect();

        assert_eq!(lengths, [1 + 1_312 + VECTOR_IDENTITY_TAIL_LEN, 1, 1]);
    }

    #[test]
    fn a_lane_belongs_to_one_vector_account() {
        let programs = VectorPrograms::for_cluster(Cluster::Localnet);
        let data = [[2; 32], [3; 32]].concat().into_iter().chain([0; 8]).collect::<Vec<u8>>();
        let read = |owner, wallet| VectorLane::read(programs, Address([1; 32]), owner, &data, &Address(wallet));

        assert_eq!(read(programs.core, [3; 32]), Ok(VectorLane { address: Address([1; 32]), nonce: [2; 32] }));
        assert!(read(programs.core, [4; 32]).is_err());
        assert!(read(Address::default(), [3; 32]).is_err());
    }
}
