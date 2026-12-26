//! The parts of the Squads v4 program that `squads-builder` and `intents-squads` both write or read
//! (`Squads-Protocol/v4`, `programs/squads_multisig_program`): the permission bits, the seeds, the
//! discriminators, the arguments of `multisig_create_v2`, and the fields of the multisig and the
//! program config. Each account is an Anchor account in borsh: an 8-byte discriminator, then its
//! fields in order.
//!
//! `squads-builder` builds without link-time optimization. It can inline a reader of this module
//! only when the reader is `#[inline]`, so the readers that it calls most have the attribute.

use alloc::vec::Vec;

use intents_spec::Address;

/// `SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf`.
pub const SQUADS_PROGRAM: Address = Address([
    6, 129, 196, 206, 71, 226, 35, 104, 184, 177, 85, 94, 200, 135, 175, 9, 46, 252, 126, 251, 182, 108, 163, 245, 47,
    191, 104, 212, 172, 156, 183, 168,
]);

/// `Permission::Initiate` in a member's mask.
pub const INITIATE: u8 = 1;
/// `Permission::Vote` in a member's mask.
pub const VOTE: u8 = 1 << 1;
/// `Permission::Execute` in a member's mask.
pub const EXECUTE: u8 = 1 << 2;
pub const ALL_PERMISSIONS: u8 = INITIATE | VOTE | EXECUTE;

/// The seeds of Squads' program addresses (`state/seeds.rs`).
pub const SEED_PREFIX: &[u8] = b"multisig";
pub const SEED_MULTISIG: &[u8] = b"multisig";
pub const SEED_PROGRAM_CONFIG: &[u8] = b"program_config";
pub const SEED_VAULT: &[u8] = b"vault";
pub const SEED_TRANSACTION: &[u8] = b"transaction";
pub const SEED_PROPOSAL: &[u8] = b"proposal";
pub const SEED_BATCH_TRANSACTION: &[u8] = b"batch_transaction";
pub const SEED_EPHEMERAL_SIGNER: &[u8] = b"ephemeral_signer";

/// The vault that signs every transaction that the builder stores.
pub const FIRST_VAULT: [u8; 1] = [0];

/// `sha256("global:<instruction>")[..8]` of each Squads instruction that this repository builds.
pub const MULTISIG_CREATE_V2: [u8; 8] = [0x32, 0xdd, 0xc7, 0x5d, 0x28, 0xf5, 0x8b, 0xe9];
pub const PROPOSAL_APPROVE: [u8; 8] = [0x90, 0x25, 0xa4, 0x88, 0xbc, 0xd8, 0x2a, 0xf8];
/// `proposal_approve` with no memo.
pub const PROPOSAL_APPROVE_DATA: [u8; 9] = {
    let [a, b, c, d, e, f, g, h] = PROPOSAL_APPROVE;

    [a, b, c, d, e, f, g, h, NO_MEMO]
};
/// The borsh `None` of a vote's memo.
pub const NO_MEMO: u8 = 0;
pub const PROPOSAL_REJECT: [u8; 8] = [0xf3, 0x3e, 0x86, 0x9c, 0xe6, 0x6a, 0xf6, 0x87];
pub const PROPOSAL_CREATE: [u8; 8] = [0xdc, 0x3c, 0x49, 0xe0, 0x1e, 0x6c, 0x4f, 0x9f];
pub const VAULT_TRANSACTION_CREATE: [u8; 8] = [0x30, 0xfa, 0x4e, 0xa8, 0xd0, 0xe2, 0xda, 0xd3];
pub const VAULT_TRANSACTION_EXECUTE: [u8; 8] = [0xc2, 0x08, 0xa1, 0x57, 0x99, 0xa4, 0x19, 0xab];
pub const BATCH_ADD_TRANSACTION: [u8; 8] = [0x59, 0x64, 0xe0, 0x12, 0x45, 0x46, 0x36, 0x4c];
pub const BATCH_EXECUTE_TRANSACTION: [u8; 8] = [0xac, 0x2c, 0xb3, 0x98, 0x15, 0x7f, 0xea, 0xb4];
pub const CONFIG_TRANSACTION_CREATE: [u8; 8] = [0x9b, 0xec, 0x57, 0xe4, 0x89, 0x4b, 0x51, 0x27];
pub const CONFIG_TRANSACTION_EXECUTE: [u8; 8] = [0x72, 0x92, 0xf4, 0xbd, 0xfc, 0x8c, 0x24, 0x28];

/// `sha256("account:<account>")[..8]` of the accounts that both sides read.
pub const MULTISIG_DISCRIMINATOR: [u8; 8] = [0xe0, 0x74, 0x79, 0xba, 0x44, 0xa1, 0x4f, 0xec];
pub const PROGRAM_CONFIG_DISCRIMINATOR: [u8; 8] = [0xc4, 0xd2, 0x5a, 0xe7, 0x90, 0x95, 0x8c, 0x3f];

/// A member's key, then its permissions mask.
pub type Member = [u8; MEMBER_LEN];
const MEMBER_LEN: usize = 33;

/// The discriminator, the create key, the config authority, the threshold, the time lock, the two
/// indexes, the largest rent collector, the bump, and the members' length.
const MULTISIG_FIXED_LEN: usize = 8 + 32 + 32 + 2 + 4 + 8 + 8 + 33 + 1 + 4;

/// The data of an account that does not hold the fields that its reader expects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed;

/// Borsh read from the front of the fields after an account's discriminator.
pub struct Reader<'d>(&'d [u8]);

impl<'d> Reader<'d> {
    pub fn new(fields: &'d [u8]) -> Self {
        Self(fields)
    }

    pub fn take(&mut self, len: usize) -> Result<&'d [u8], Malformed> {
        let (taken, rest) = self.0.split_at_checked(len).ok_or(Malformed)?;
        self.0 = rest;

        Ok(taken)
    }

    pub fn array<const N: usize>(&mut self) -> Result<&'d [u8; N], Malformed> {
        self.take(N)?.first_chunk::<N>().ok_or(Malformed)
    }

    /// The bytes that are not read yet.
    pub fn rest(self) -> &'d [u8] {
        self.0
    }

    #[inline]
    pub fn byte(&mut self) -> Result<u8, Malformed> {
        let [byte] = *self.array()?;

        Ok(byte)
    }

    #[inline]
    pub fn address(&mut self) -> Result<&'d [u8; 32], Malformed> {
        self.array()
    }

    #[inline]
    pub fn u32(&mut self) -> Result<u32, Malformed> {
        Ok(u32::from_le_bytes(*self.array()?))
    }

    #[inline]
    pub fn u64(&mut self) -> Result<u64, Malformed> {
        Ok(u64::from_le_bytes(*self.array()?))
    }

    /// A borsh length, then `item_len` bytes for each item.
    #[inline]
    pub fn list(&mut self, item_len: usize) -> Result<&'d [u8], Malformed> {
        let count = usize::try_from(self.u32()?).map_err(|_| Malformed)?;

        self.take(count.checked_mul(item_len).ok_or(Malformed)?)
    }
}

/// A multisig's settings and members, read in place.
pub struct Settings<'d> {
    pub config_authority: &'d [u8; 32],
    pub threshold: u16,
    pub time_lock: u32,
    /// The index of the multisig's last transaction. The next one takes the index after it.
    pub transaction_index: u64,
    /// A proposal takes votes only when its index is after this one.
    pub stale_transaction_index: u64,
    pub members: &'d [Member],
}

impl<'d> Settings<'d> {
    /// The create key, the config authority, the threshold, the time lock, the transaction index,
    /// the stale index, the optional rent collector, the bump, then the members.
    #[inline]
    pub fn read(fields: &'d [u8]) -> Result<Self, Malformed> {
        let mut reader = Reader::new(fields);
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
    #[inline]
    pub fn permissions_of(&self, member: &[u8; 32]) -> u8 {
        let permissions = self.members.iter().find_map(|[key @ .., mask]| (key == member).then_some(*mask));

        permissions.unwrap_or_default()
    }
}

/// The data length of a multisig with `members` members. Squads grows a multisig to fit its members
/// before it adds one.
pub fn multisig_len(members: usize) -> usize {
    MULTISIG_FIXED_LEN.saturating_add(members.saturating_mul(MEMBER_LEN))
}

/// Squads' program config: its authority, the creation fee, then the treasury.
pub struct ProgramConfig<'d> {
    pub creation_fee: u64,
    pub treasury: &'d [u8; 32],
}

impl<'d> ProgramConfig<'d> {
    pub fn read(fields: &'d [u8]) -> Result<Self, Malformed> {
        let mut reader = Reader::new(fields);
        reader.address()?;
        let creation_fee = reader.u64()?;

        Ok(Self { creation_fee, treasury: reader.address()? })
    }
}

/// The data of `multisig_create_v2` for `members` and `threshold`, with no config authority, no time
/// lock, no rent collector and no memo.
pub fn create_multisig_data(members: &[Member], threshold: u16) -> Option<Vec<u8>> {
    const NONE: u8 = 0;
    const NO_TIME_LOCK: u32 = 0;

    let count = u32::try_from(members.len()).ok()?;

    Some(
        MULTISIG_CREATE_V2
            .into_iter()
            .chain([NONE])
            .chain(threshold.to_le_bytes())
            .chain(count.to_le_bytes())
            .chain(members.iter().flatten().copied())
            .chain(NO_TIME_LOCK.to_le_bytes())
            .chain([NONE, NONE])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(key: u8, permissions: u8) -> Member {
        let mut member = [key; MEMBER_LEN];
        let [.., mask] = &mut member;
        *mask = permissions;

        member
    }

    #[test]
    fn the_create_data_lists_each_member_with_its_permissions() {
        let data = create_multisig_data(&[member(1, ALL_PERMISSIONS), member(2, VOTE)], 2);

        let expected: Vec<u8> = [
            &MULTISIG_CREATE_V2[..],
            &[0],
            &2u16.to_le_bytes(),
            &2u32.to_le_bytes(),
            &[1; 32],
            &[7],
            &[2; 32],
            &[2],
            &0u32.to_le_bytes(),
            &[0, 0],
        ]
        .concat();
        assert_eq!(data, Some(expected));
    }

    #[test]
    fn a_multisig_holds_its_fixed_fields_then_its_members() {
        assert_eq!(multisig_len(2), 198);
    }

    #[test]
    fn the_settings_name_each_member_and_its_permissions() {
        let fields = [
            &[3; 32][..],
            &[4; 32],
            &2u16.to_le_bytes(),
            &60u32.to_le_bytes(),
            &9u64.to_le_bytes(),
            &5u64.to_le_bytes(),
            &[0, 255],
            &1u32.to_le_bytes(),
            &member(7, VOTE),
        ]
        .concat();

        let settings = Settings::read(&fields).unwrap();

        assert_eq!(
            (settings.threshold, settings.time_lock, settings.transaction_index, settings.stale_transaction_index),
            (2, 60, 9, 5)
        );
        assert_eq!(settings.permissions_of(&[7; 32]), VOTE);
        assert_eq!(settings.permissions_of(&[8; 32]), 0);
        assert!(Settings::read(&fields[..100]).is_err());
    }

    #[test]
    fn the_program_config_holds_the_fee_then_the_treasury() {
        let fields = [&[3; 32][..], &7u64.to_le_bytes(), &[9; 32]].concat();

        let config = ProgramConfig::read(&fields).unwrap();

        assert_eq!((config.creation_fee, config.treasury), (7, &[9; 32]));
    }
}
