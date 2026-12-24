//! The Squads v4 instructions that the builder returns, and the Squads v4 accounts that it reads, in
//! place. Each account is an Anchor account in borsh: an 8-byte discriminator, then its fields in
//! order (`Squads-Protocol/v4`, `programs/squads_multisig_program/src/state`).

use alloc::vec::Vec;

use intents_builder::account::{AccountData, ProgramAccount};
use intents_builder::address::from_spec;
use intents_builder::{Build, BuildError};
use intents_engine::program_address;
use intents_spec::Address as SpecAddress;
use pinocchio::address::Address;

use crate::refusal::Refusal;

pub use squads_builder_layout::program::{
    multisig_len, Malformed, Reader, Settings, ALL_PERMISSIONS, BATCH_ADD_TRANSACTION, BATCH_EXECUTE_TRANSACTION,
    CONFIG_TRANSACTION_EXECUTE, EXECUTE, FIRST_VAULT, INITIATE, PROPOSAL_APPROVE_DATA, PROPOSAL_CREATE,
    SEED_BATCH_TRANSACTION, SEED_EPHEMERAL_SIGNER, SEED_MULTISIG, SEED_PREFIX, SEED_PROPOSAL, SEED_TRANSACTION,
    SEED_VAULT, VAULT_TRANSACTION_CREATE, VAULT_TRANSACTION_EXECUTE, VOTE,
};
use squads_builder_layout::program::{MULTISIG_DISCRIMINATOR, SQUADS_PROGRAM};

pub const SQUADS: Address = from_spec(SQUADS_PROGRAM);

/// `ProposalStatus::Draft`, the only status in which a batch takes transactions.
pub const DRAFT: u8 = 0;
/// `ProposalStatus::Active`, the only status that takes an approval.
pub const ACTIVE: u8 = 1;
/// `ProposalStatus::Approved`, the only status that executes.
pub const APPROVED: u8 = 3;
/// `ProposalStatus::Cancelled`, the last status that Squads defines.
pub const CANCELLED: u8 = 6;

/// The fields of `data`, after its discriminator.
pub fn fields<'d, T: ProgramAccount>(data: &'d AccountData<'_, T>) -> Reader<'d> {
    Reader::new(data.get(T::DISCRIMINATOR.len()..).unwrap_or_default())
}

/// A Squads multisig.
pub struct Multisig;

impl ProgramAccount for Multisig {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &MULTISIG_DISCRIMINATOR;
}

/// The settings and the members of `data`.
pub fn settings<'d>(data: &'d AccountData<'_, Multisig>) -> Result<Settings<'d>, Refusal> {
    Ok(Settings::read(fields(data).rest())?)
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
        let mut reader = fields(data);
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
}

/// `ProposalStatus::Executing`, a status that Squads no longer sets, and the only one with no time.
const EXECUTING: u8 = 4;

/// The multisig that an instruction names, and the index of a transaction of it.
#[derive(Clone, Copy)]
pub struct NamedTransaction<'a> {
    pub multisig: &'a Address,
    pub index: u64,
}

impl NamedTransaction<'_> {
    /// Refuses a stored account of another multisig or index.
    pub fn require(self, stored_multisig: &[u8; 32], stored_index: u64) -> Result<(), Refusal> {
        match self.multisig.as_array() == stored_multisig && self.index == stored_index {
            true => Ok(()),
            false => Err(Refusal::WrongTransaction),
        }
    }
}

/// A transaction of any kind that a proposal votes on, such as a vault, a config or a batch
/// transaction. It matches every account of Squads.
pub struct StoredTransaction;

impl ProgramAccount for StoredTransaction {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &[];
}

/// A vault transaction's multisig, its index, its vault, the bumps of its ephemeral signers, and the
/// message that it stores.
pub struct VaultTransaction<'d> {
    pub multisig: &'d [u8; 32],
    pub index: u64,
    pub vault_index: u8,
    pub vault_bump: u8,
    pub ephemeral_bumps: &'d [u8],
    pub message: &'d [u8],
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
        let [_, vault_index, vault_bump] = *reader.array()?;
        let ephemeral_bumps = reader.list(1)?;

        Ok(Self { multisig, index, vault_index, vault_bump, ephemeral_bumps, message: reader.rest() })
    }

    /// The vault that signs the transaction's instructions.
    pub fn vault(&self) -> Result<SpecAddress, Refusal> {
        vault_address(self.multisig, self.vault_index, self.vault_bump)
    }
}

/// The seeds of the multisig's vault with `vault_index`.
pub fn vault_seeds<'s>(multisig: &'s [u8; 32], vault_index: &'s [u8; 1]) -> [&'s [u8]; 4] {
    [SEED_PREFIX, multisig, SEED_VAULT, vault_index]
}

/// The multisig's first vault, with the canonical bump.
pub fn first_vault(build: &Build<'_>, multisig: &Address) -> Result<Address, BuildError> {
    build.program_address(&vault_seeds(multisig.as_array(), &FIRST_VAULT), &SQUADS)
}

/// The multisig's vault with `vault_index`, by the `bump` that Squads stored.
pub fn vault_address(multisig: &[u8; 32], vault_index: u8, bump: u8) -> Result<SpecAddress, Refusal> {
    program_address(&vault_seeds(multisig, &[vault_index]), bump, &SQUADS_SPEC).ok_or(Refusal::BadAccount)
}

/// The addresses that Squads signs a stored message for by their seeds: the vault and the ephemeral
/// signers.
pub struct SquadsSigners(Vec<SpecAddress>);

impl SquadsSigners {
    /// Squads derives the ephemeral signers from `ephemeral_base`, which is the vault transaction or
    /// the batch, and from the bumps that it stored.
    pub fn new(vault: SpecAddress, ephemeral_base: &Address, ephemeral_bumps: &[u8]) -> Result<Self, Refusal> {
        let ephemeral_signers = (0..=u8::MAX).zip(ephemeral_bumps).map(|(index, bump)| {
            let seeds: [&[u8]; 4] = [SEED_PREFIX, ephemeral_base.as_ref(), SEED_EPHEMERAL_SIGNER, &[index]];

            program_address(&seeds, *bump, &SQUADS_SPEC).ok_or(Refusal::BadAccount)
        });

        core::iter::once(Ok(vault)).chain(ephemeral_signers).collect::<Result<_, _>>().map(Self)
    }

    pub fn contains(&self, address: &SpecAddress) -> bool {
        self.0.contains(address)
    }
}

const SQUADS_SPEC: SpecAddress = SQUADS_PROGRAM;

#[cfg(test)]
mod tests {
    use super::*;

    use squads_builder_layout::program::{
        CONFIG_TRANSACTION_CREATE, MULTISIG_CREATE_V2, PROGRAM_CONFIG_DISCRIMINATOR, PROPOSAL_APPROVE, PROPOSAL_REJECT,
    };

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

    /// Each discriminator is the first 8 bytes of the SHA-256 of its Squads instruction or account name.
    #[test]
    fn the_discriminators_name_their_squads_instructions() {
        let discriminator = |name: &str| {
            let digest = solana_sha256_hasher::hash(name.as_bytes()).to_bytes();
            digest.get(..8).map(<[u8]>::to_vec).unwrap_or_default()
        };
        let pinned: [(&[u8], &str); 13] = [
            (&MULTISIG_CREATE_V2, "global:multisig_create_v2"),
            (&PROPOSAL_APPROVE, "global:proposal_approve"),
            (&PROPOSAL_REJECT, "global:proposal_reject"),
            (&PROPOSAL_CREATE, "global:proposal_create"),
            (&VAULT_TRANSACTION_CREATE, "global:vault_transaction_create"),
            (&VAULT_TRANSACTION_EXECUTE, "global:vault_transaction_execute"),
            (&BATCH_ADD_TRANSACTION, "global:batch_add_transaction"),
            (&BATCH_EXECUTE_TRANSACTION, "global:batch_execute_transaction"),
            (&CONFIG_TRANSACTION_CREATE, "global:config_transaction_create"),
            (&CONFIG_TRANSACTION_EXECUTE, "global:config_transaction_execute"),
            (&MULTISIG_DISCRIMINATOR, "account:Multisig"),
            (&PROGRAM_CONFIG_DISCRIMINATOR, "account:ProgramConfig"),
            (&PROPOSAL_APPROVE_DATA[..8], "global:proposal_approve"),
        ];

        for (bytes, name) in pinned {
            assert_eq!(bytes.to_vec(), discriminator(name), "{name}");
        }

        assert_eq!(PROPOSAL_APPROVE_DATA.last(), Some(&0));
    }
}
