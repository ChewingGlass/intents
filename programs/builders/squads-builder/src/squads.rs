//! The Squads v4 instructions that the builder returns, and the Squads v4 accounts that it reads, in
//! place. Each account is an Anchor account in borsh: an 8-byte discriminator, then its fields in
//! order (`Squads-Protocol/v4`, `programs/squads_multisig_program/src/state`).

use intents_builder::account::{AccountData, ProgramAccount};
use intents_engine::program_address;
use intents_spec::Address as SpecAddress;
use pinocchio::address::Address;

use crate::refusal::Refusal;

pub const SQUADS: Address = Address::from_str_const("SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf");
pub const REGISTRY: Address = Address::new_from_array(intents_spec::REGISTRY_PROGRAM.0);

/// `proposal_approve` with no memo.
pub const PROPOSAL_APPROVE: [u8; 9] = [0x90, 0x25, 0xa4, 0x88, 0xbc, 0xd8, 0x2a, 0xf8, 0];
/// `proposal_reject` with no memo.
pub const PROPOSAL_REJECT: [u8; 9] = [0xf3, 0x3e, 0x86, 0x9c, 0xe6, 0x6a, 0xf6, 0x87, 0];
/// `proposal_cancel` with no memo.
pub const PROPOSAL_CANCEL: [u8; 9] = [0x1b, 0x2a, 0x7f, 0xed, 0x26, 0xa3, 0x54, 0xcb, 0];
pub const VAULT_TRANSACTION_EXECUTE: [u8; 8] = [0xc2, 0x08, 0xa1, 0x57, 0x99, 0xa4, 0x19, 0xab];
pub const VAULT_TRANSACTION_CREATE: [u8; 8] = [0x30, 0xfa, 0x4e, 0xa8, 0xd0, 0xe2, 0xda, 0xd3];
pub const PROPOSAL_CREATE: [u8; 8] = [0xdc, 0x3c, 0x49, 0xe0, 0x1e, 0x6c, 0x4f, 0x9f];
pub const CONFIG_TRANSACTION_EXECUTE: [u8; 8] = [0x72, 0x92, 0xf4, 0xbd, 0xfc, 0x8c, 0x24, 0x28];

/// `Permission::Initiate` in a member's mask.
pub const INITIATE: u8 = 1;
/// `Permission::Vote` in a member's mask.
pub const VOTE: u8 = 1 << 1;
/// `Permission::Execute` in a member's mask.
pub const EXECUTE: u8 = 1 << 2;
/// The mask of an address that is no member.
const NO_PERMISSIONS: u8 = 0;
/// `ProposalStatus::Active`, the only status that takes an approval or a rejection.
pub const ACTIVE: u8 = 1;
/// `ProposalStatus::Approved`, the only status that executes or takes a cancellation.
pub const APPROVED: u8 = 3;

/// Borsh read from the front of an account's data, past its discriminator.
pub struct Reader<'d>(&'d [u8]);

impl<'d> Reader<'d> {
    pub fn fields<T: ProgramAccount>(data: &'d AccountData<'_, T>) -> Self {
        Self(data.get(T::DISCRIMINATOR.len()..).unwrap_or_default())
    }

    #[cfg(test)]
    pub fn new(fields: &'d [u8]) -> Self {
        Self(fields)
    }

    pub fn take(&mut self, len: usize) -> Result<&'d [u8], Refusal> {
        let (taken, rest) = self.0.split_at_checked(len).ok_or(Refusal::BadAccount)?;
        self.0 = rest;

        Ok(taken)
    }

    pub fn array<const N: usize>(&mut self) -> Result<&'d [u8; N], Refusal> {
        self.take(N)?.first_chunk::<N>().ok_or(Refusal::BadAccount)
    }

    pub fn byte(&mut self) -> Result<u8, Refusal> {
        let [byte] = *self.array()?;

        Ok(byte)
    }

    pub fn address(&mut self) -> Result<&'d [u8; 32], Refusal> {
        self.array()
    }

    pub fn u32(&mut self) -> Result<u32, Refusal> {
        Ok(u32::from_le_bytes(*self.array()?))
    }

    pub fn u64(&mut self) -> Result<u64, Refusal> {
        Ok(u64::from_le_bytes(*self.array()?))
    }

    /// A borsh length, then `item_len` bytes for each item.
    pub fn list(&mut self, item_len: usize) -> Result<&'d [u8], Refusal> {
        let count = usize::try_from(self.u32()?).map_err(|_| Refusal::BadAccount)?;

        self.take(count.checked_mul(item_len).ok_or(Refusal::BadAccount)?)
    }
}

/// The multisig's time lock, its stale index, after which a proposal can take votes, and the
/// permissions of `member`, which are none for an address that is no member.
pub struct Multisig {
    pub time_lock: u32,
    /// The index of the multisig's last transaction. The next one takes the index after it.
    pub transaction_index: u64,
    pub stale_transaction_index: u64,
    pub member_permissions: u8,
    pub members: usize,
}

/// The data length of a multisig with `members` members: the fixed fields, the largest rent
/// collector, then the members. Squads grows a multisig to fit its members before it adds one.
pub fn multisig_len(members: usize) -> usize {
    MULTISIG_FIXED_LEN.saturating_add(members.saturating_mul(MEMBER_LEN))
}

/// The discriminator, the create key, the config authority, the threshold, the time lock, the
/// two indexes, the rent collector, the bump, and the members' length.
const MULTISIG_FIXED_LEN: usize = 8 + 32 + 32 + 2 + 4 + 8 + 8 + 33 + 1 + 4;
const MEMBER_LEN: usize = 33;

impl Multisig {
    pub fn read(data: &AccountData<'_, Settings<'_>>, member: &Address) -> Result<Self, Refusal> {
        let settings = Settings::read(data)?;

        Ok(Self {
            time_lock: settings.time_lock,
            transaction_index: settings.transaction_index,
            stale_transaction_index: settings.stale_transaction_index,
            member_permissions: settings.permissions_of(member),
            members: settings.members.len(),
        })
    }
}

/// A multisig's settings and members, read in place.
pub struct Settings<'d> {
    pub config_authority: &'d [u8; 32],
    pub threshold: u16,
    pub time_lock: u32,
    pub transaction_index: u64,
    pub stale_transaction_index: u64,
    pub members: &'d [Member],
}

/// A member's key, then its permissions mask.
pub type Member = [u8; MEMBER_LEN];

impl ProgramAccount for Settings<'_> {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &[0xe0, 0x74, 0x79, 0xba, 0x44, 0xa1, 0x4f, 0xec];
}

impl<'d> Settings<'d> {
    /// The create key, the config authority, the threshold, the time lock, the transaction index,
    /// the stale index, the optional rent collector, the bump, then the members.
    pub fn read(data: &'d AccountData<'_, Settings<'_>>) -> Result<Self, Refusal> {
        let mut reader = Reader::fields(data);
        reader.address()?;
        let config_authority = reader.address()?;
        let threshold = u16::from_le_bytes(*reader.array()?);
        let time_lock = reader.u32()?;
        let transaction_index = reader.u64()?;
        let stale_transaction_index = reader.u64()?;

        if reader.byte()? == 1 {
            reader.address()?;
        }

        reader.byte()?;
        let members = reader.list(MEMBER_LEN)?.as_chunks::<MEMBER_LEN>().0;

        Ok(Self { config_authority, threshold, time_lock, transaction_index, stale_transaction_index, members })
    }

    pub fn is_member(&self, key: &[u8; 32]) -> bool {
        self.members.iter().any(|entry| entry.starts_with(key))
    }

    /// The permissions of `member`, which are none for an address that is no member.
    pub fn permissions_of(&self, member: &Address) -> u8 {
        let permissions = self.members.iter().find_map(|entry| {
            let (key, mask) = entry.split_at(32);

            (key == member.as_ref()).then(|| mask.first().copied()).flatten()
        });

        permissions.unwrap_or(NO_PERMISSIONS)
    }
}

/// A proposal's multisig, its transaction index, its status, and the members who approved,
/// rejected and cancelled it. Every status but `Executing` holds the time it began.
pub struct Proposal<'d> {
    pub multisig: &'d [u8; 32],
    pub transaction_index: u64,
    pub status: u8,
    pub status_since: Option<i64>,
    pub approved: &'d [[u8; 32]],
    pub rejected: &'d [[u8; 32]],
    pub cancelled: &'d [[u8; 32]],
}

impl ProgramAccount for Proposal<'_> {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &[0x1a, 0x5e, 0xbd, 0xbb, 0x74, 0x88, 0x35, 0x21];
}

impl<'d> Proposal<'d> {
    pub fn read(data: &'d AccountData<'_, Proposal<'_>>) -> Result<Self, Refusal> {
        let mut reader = Reader::fields(data);
        let multisig = reader.address()?;
        let transaction_index = reader.u64()?;
        let status = reader.byte()?;
        let status_since = match status {
            EXECUTING => None,
            _ => Some(i64::from_le_bytes(*reader.array()?)),
        };
        reader.byte()?;
        let approved = reader.list(32)?.as_chunks::<32>().0;
        let rejected = reader.list(32)?.as_chunks::<32>().0;
        let cancelled = reader.list(32)?.as_chunks::<32>().0;

        Ok(Self { multisig, transaction_index, status, status_since, approved, rejected, cancelled })
    }

    /// The borsh length of the proposal with `cancellations` cancellations, which Squads writes
    /// back into the account without growing it.
    pub fn len_with(&self, cancellations: usize) -> usize {
        let status_len = if self.status_since.is_some() { 1 + 8 } else { 1 };
        let keys = self.approved.len().saturating_add(self.rejected.len()).saturating_add(cancellations);

        PROPOSAL_FIXED_LEN.saturating_add(status_len).saturating_add(keys.saturating_mul(32))
    }
}

/// The discriminator, the multisig, the index, the bump, and the lengths of the three key lists.
const PROPOSAL_FIXED_LEN: usize = 8 + 32 + 8 + 1 + 3 * 4;

/// `ProposalStatus::Executing`, a status that Squads no longer sets, and the only one with no time.
const EXECUTING: u8 = 4;

/// A transaction of any kind that a proposal votes on, such as a vault, a config or a batch
/// transaction.
pub struct StoredTransaction;

impl ProgramAccount for StoredTransaction {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &[];
}

/// A vault transaction's multisig, its index, its bumps, and the message that it stores.
pub struct VaultTransaction<'d> {
    pub multisig: &'d [u8; 32],
    pub index: u64,
    pub bump: u8,
    pub vault_index: u8,
    pub vault_bump: u8,
    pub ephemeral_signer_bumps: &'d [u8],
    pub message: Reader<'d>,
}

impl ProgramAccount for VaultTransaction<'_> {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &[0xa8, 0xfa, 0xa2, 0x64, 0x51, 0x0e, 0xa2, 0xcf];
}

impl<'d> VaultTransaction<'d> {
    /// The multisig, the creator, the index, three bumps, and the ephemeral signers' bumps come
    /// before the message.
    pub fn read(mut reader: Reader<'d>) -> Result<Self, Refusal> {
        let multisig = reader.address()?;
        reader.address()?;
        let index = reader.u64()?;
        let [bump, vault_index, vault_bump] = *reader.array()?;
        let ephemeral_signer_bumps = reader.list(1)?;

        Ok(Self { multisig, index, bump, vault_index, vault_bump, ephemeral_signer_bumps, message: reader })
    }

    /// Whether `address` is this transaction's account. Squads stores canonical bumps, so each
    /// address derives with one hash.
    pub fn is_at(&self, address: &SpecAddress) -> bool {
        let index = self.index.to_le_bytes();
        let seeds: [&[u8]; 4] = [SEED_PREFIX, self.multisig, SEED_TRANSACTION, &index];

        program_address(&seeds, self.bump, &SQUADS_SPEC) == Some(*address)
    }

    /// The ephemeral signer that binds a stored check to the transaction at `address`.
    pub fn binding_signer(&self, address: &SpecAddress) -> Result<SpecAddress, Refusal> {
        self.ephemeral_signer(address, BINDING_SIGNER)
    }

    /// The ephemeral signers of the transaction at `address`: the binding signer, then the new
    /// accounts.
    pub fn ephemeral_signers(&self, address: &SpecAddress) -> Result<EphemeralSigners, Refusal> {
        let count = u8::try_from(self.ephemeral_signer_bumps.len()).map_err(|_| Refusal::BadAccount)?;
        let signers = (0..count).map(|index| self.ephemeral_signer(address, index)).collect::<Result<_, _>>()?;

        Ok(EphemeralSigners(signers))
    }

    fn ephemeral_signer(&self, address: &SpecAddress, index: u8) -> Result<SpecAddress, Refusal> {
        let bump = *self.ephemeral_signer_bumps.get(usize::from(index)).ok_or(Refusal::NotBindable)?;
        let seeds: [&[u8]; 4] = [SEED_PREFIX, &address.0, SEED_EPHEMERAL_SIGNER, &[index]];

        program_address(&seeds, bump, &SQUADS_SPEC).ok_or(Refusal::BadAccount)
    }

    /// The vault that signs the transaction's instructions.
    pub fn vault(&self) -> Result<SpecAddress, Refusal> {
        let seeds: [&[u8]; 4] = [SEED_PREFIX, self.multisig, SEED_VAULT, &[self.vault_index]];

        program_address(&seeds, self.vault_bump, &SQUADS_SPEC).ok_or(Refusal::BadAccount)
    }
}

/// The addresses that Squads signs for only while it executes one transaction. Its one constructor,
/// [`VaultTransaction::ephemeral_signers`], derives them from the transaction's seeds.
pub struct EphemeralSigners(Vec<SpecAddress>);

impl EphemeralSigners {
    pub fn addresses(&self) -> &[SpecAddress] {
        &self.0
    }
}

const SQUADS_SPEC: SpecAddress = SpecAddress(SQUADS.to_bytes());

/// The seeds of Squads' program addresses (`Squads-Protocol/v4`, `programs/squads_multisig_program/src/state/seeds.rs`).
pub const SEED_PREFIX: &[u8] = b"multisig";
pub const SEED_TRANSACTION: &[u8] = b"transaction";
pub const SEED_VAULT: &[u8] = b"vault";
pub const SEED_EPHEMERAL_SIGNER: &[u8] = b"ephemeral_signer";

/// The ephemeral signer that binds a stored `verify_intent_v1` to the transaction that runs it.
pub const BINDING_SIGNER: u8 = 0;

#[cfg(test)]
mod tests {
    use super::*;

    /// `config_transaction_create`, which only the static config proposals build.
    const CONFIG_TRANSACTION_CREATE: [u8; 8] = [0x9b, 0xec, 0x57, 0xe4, 0x89, 0x4b, 0x51, 0x27];

    fn funder_slot(data_prefix: &[u8], account: u8) -> alloc::string::String {
        let hex: alloc::string::String = data_prefix.iter().map(|byte| alloc::format!("{byte:02x}")).collect();
        let squads = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";

        assert_eq!(SQUADS, Address::from_str_const(squads));
        alloc::format!(r#"{{"program":"{squads}","dataPrefix":"{hex}","account":"{account}"}}"#)
    }

    /// The document's text without whitespace, so that its layout does not matter to a search.
    fn compact(text: &str) -> alloc::string::String {
        text.split_whitespace().collect()
    }

    /// Each implementation that builds a Squads instruction with the rent payer declares its slot.
    #[test]
    fn the_implementations_declare_the_squads_funder_slots() {
        let propose =
            compact(include_str!("../../../../definitions/chewing.glass/implementations/squads/v4/propose.json"));
        let threshold = compact(include_str!(
            "../../../../definitions/chewing.glass/implementations/squads/v4/proposeThreshold.json"
        ));
        let execute_config =
            compact(include_str!("../../../../definitions/chewing.glass/implementations/squads/v4/executeConfig.json"));

        assert!(propose.contains(&funder_slot(&VAULT_TRANSACTION_CREATE, 3)));
        assert!(propose.contains(&funder_slot(&PROPOSAL_CREATE, 3)));
        assert!(threshold.contains(&funder_slot(&CONFIG_TRANSACTION_CREATE, 3)));
        assert!(threshold.contains(&funder_slot(&PROPOSAL_CREATE, 3)));
        assert!(execute_config.contains(&funder_slot(&CONFIG_TRANSACTION_EXECUTE, 4)));
    }

    /// Each vote's discriminator is the first 8 bytes of the SHA-256 of its Squads instruction name.
    #[test]
    fn the_vote_discriminators_name_their_squads_instructions() {
        let discriminator = |name: &str| {
            let digest = solana_sha256_hasher::hash(alloc::format!("global:{name}").as_bytes()).to_bytes();
            digest.get(..8).map(<[u8]>::to_vec).unwrap_or_default()
        };

        assert_eq!(PROPOSAL_APPROVE.get(..8).map(<[u8]>::to_vec), Some(discriminator("proposal_approve")));
        assert_eq!(PROPOSAL_REJECT.get(..8).map(<[u8]>::to_vec), Some(discriminator("proposal_reject")));
        assert_eq!(PROPOSAL_CANCEL.get(..8).map(<[u8]>::to_vec), Some(discriminator("proposal_cancel")));
        let memos = [PROPOSAL_APPROVE.last(), PROPOSAL_REJECT.last(), PROPOSAL_CANCEL.last()];
        assert_eq!(memos, [Some(&0); 3]);
    }

    #[test]
    fn a_multisig_holds_its_fixed_fields_then_its_members() {
        assert_eq!(multisig_len(2), 198);
    }
}
