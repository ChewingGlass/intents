//! The registry's intent scratch account (`IntentScratchV1`). A begin call of the registry creates it
//! at the PDA of [`INTENT_SCRATCH_SEED`] and the fee payer, or at a new account that signs. The begin
//! call refuses an account that a begin call of the same slot wrote, so the bytes always come from
//! that call. It closes one from an earlier slot to its payer, because no transaction spans two
//! slots. `end_intent` evaluates the guards and closes the account to the payer.
//!
//! allow-verbose: the registry writes this layout, and a program that runs an intent by CPI reads it.
//! After the 8-byte discriminator come the fixed part [`IntentScratchHeaderV1`], the guards
//! (`intents_guards::SnapshotView`), then the intent's part of the text that the owner signs. The
//! fixed part holds the length of each. A top-level `begin_intent` writes no text.

use bytemuck::{Pod, Zeroable};

use crate::wire::pod::{PodU32, PodU64};
use crate::wire::region::Region;
use crate::wire::Reserved;
use crate::{Address, SpecError};

/// The seed of the fee payer's scratch account, before the payer's address.
pub const INTENT_SCRATCH_SEED: &[u8] = b"intent_scratch";
/// The first 8 bytes of the SHA-256 of `account:IntentScratchV1`, as Anchor writes it.
pub const INTENT_SCRATCH_DISCRIMINATOR: [u8; 8] = [214, 27, 217, 193, 42, 173, 93, 57];
pub const INTENT_SCRATCH_VERSION: u8 = 1;

/// The fixed part. `reserved` is zero, and a reader refuses any other bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct IntentScratchHeaderV1 {
    pub version: u8,
    pub reserved: Reserved<3>,
    /// The account that funded the scratch account, which takes the rent back.
    pub payer: Address,
    /// The slot of the begin call that wrote the account.
    pub slot: PodU64,
    pub guards_len: PodU32,
    pub text_len: PodU32,
}

pub const INTENT_SCRATCH_HEADER_LEN: usize = 8 + core::mem::size_of::<IntentScratchHeaderV1>();

const _: () = {
    assert!(core::mem::size_of::<IntentScratchHeaderV1>() == 52);
    assert!(core::mem::align_of::<IntentScratchHeaderV1>() == 1);
    assert!(core::mem::offset_of!(IntentScratchHeaderV1, version) == 0);
    assert!(core::mem::offset_of!(IntentScratchHeaderV1, reserved) == 1);
    assert!(core::mem::offset_of!(IntentScratchHeaderV1, payer) == 4);
    assert!(core::mem::offset_of!(IntentScratchHeaderV1, slot) == 36);
    assert!(core::mem::offset_of!(IntentScratchHeaderV1, guards_len) == 44);
    assert!(core::mem::offset_of!(IntentScratchHeaderV1, text_len) == 48);
    assert!(INTENT_SCRATCH_HEADER_LEN == 60);
    assert!(core::mem::size_of::<IntentScratch<'_>>() == core::mem::size_of::<[usize; 5]>());
};

impl IntentScratchHeaderV1 {
    /// The fixed part of a scratch account that `payer` funds at `slot`, or `None` when a length does
    /// not fit.
    pub fn new(payer: Address, slot: u64, guards_len: usize, text_len: usize) -> Option<Self> {
        Some(Self {
            version: INTENT_SCRATCH_VERSION,
            reserved: Reserved::ZERO,
            payer,
            slot: PodU64::new(slot),
            guards_len: PodU32::new(u32::try_from(guards_len).ok()?),
            text_len: PodU32::new(u32::try_from(text_len).ok()?),
        })
    }

    /// The length of the whole account, discriminator included.
    pub fn account_len(&self) -> Option<usize> {
        let guards = usize::try_from(self.guards_len.get()).ok()?;
        let text = usize::try_from(self.text_len.get()).ok()?;

        INTENT_SCRATCH_HEADER_LEN.checked_add(guards)?.checked_add(text)
    }
}

/// A scratch account read in place, discriminator included.
#[derive(Clone, Copy, Debug)]
pub struct IntentScratch<'a> {
    pub header: &'a IntentScratchHeaderV1,
    pub guards: &'a [u8],
    pub text: &'a [u8],
}

impl<'a> IntentScratch<'a> {
    /// The data must be exactly the fixed part, the guards and the text.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let region = Region::new(data);
        if region.slice(0, 8)? != INTENT_SCRATCH_DISCRIMINATOR {
            return Err(SpecError::WrongKind);
        }

        let header: &IntentScratchHeaderV1 = region.fixed(8)?;
        if header.version != INTENT_SCRATCH_VERSION {
            return Err(SpecError::UnsupportedVersion);
        }

        if !header.reserved.is_zero() {
            return Err(SpecError::BadCode);
        }

        if header.account_len() != Some(data.len()) {
            return Err(SpecError::LengthMismatch);
        }

        let guards_len = usize::try_from(header.guards_len.get()).map_err(|_| SpecError::OutOfBounds)?;
        let text_len = usize::try_from(header.text_len.get()).map_err(|_| SpecError::OutOfBounds)?;
        let text_at = INTENT_SCRATCH_HEADER_LEN.checked_add(guards_len).ok_or(SpecError::OutOfBounds)?;

        Ok(Self {
            header,
            guards: region.slice(INTENT_SCRATCH_HEADER_LEN, guards_len)?,
            text: region.slice(text_at, text_len)?,
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use proptest::prelude::*;
    use sha2::{Digest, Sha256};
    use std::vec::Vec;

    fn account(payer: Address, slot: u64, guards: &[u8], text: &[u8]) -> Vec<u8> {
        let header = IntentScratchHeaderV1::new(payer, slot, guards.len(), text.len()).unwrap();

        [&INTENT_SCRATCH_DISCRIMINATOR[..], bytemuck::bytes_of(&header), guards, text].concat()
    }

    #[test]
    fn the_discriminator_is_the_hash_of_the_account_name() {
        let digest = Sha256::digest(b"account:IntentScratchV1");

        assert_eq!(digest.get(..8), Some(&INTENT_SCRATCH_DISCRIMINATOR[..]));
    }

    #[test]
    fn a_reader_refuses_other_bytes_in_the_fixed_part() {
        let data = account(Address([3; 32]), 9, b"guards", b"text");
        let mut reserved = data.clone();
        reserved[9] = 1;
        let mut version = data.clone();
        version[8] = 2;

        assert!(matches!(IntentScratch::parse(&reserved), Err(SpecError::BadCode)));
        assert!(matches!(IntentScratch::parse(&version), Err(SpecError::UnsupportedVersion)));
        assert!(matches!(IntentScratch::parse(&[&data[..], &[0]].concat()), Err(SpecError::LengthMismatch)));
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..128)) {
            let _ = IntentScratch::parse(&bytes);
            let prefixed = [&INTENT_SCRATCH_DISCRIMINATOR[..], &bytes].concat();
            let _ = IntentScratch::parse(&prefixed);
        }

        #[test]
        fn written_accounts_read_back(
            payer in any::<[u8; 32]>(),
            slot in any::<u64>(),
            guards in proptest::collection::vec(any::<u8>(), 0..64),
            text in proptest::collection::vec(any::<u8>(), 0..64),
        ) {
            let data = account(Address(payer), slot, &guards, &text);
            let scratch = IntentScratch::parse(&data).unwrap();

            prop_assert_eq!(scratch.header.payer, Address(payer));
            prop_assert_eq!(scratch.header.slot.get(), slot);
            prop_assert_eq!(scratch.guards, guards.as_slice());
            prop_assert_eq!(scratch.text, text.as_slice());
        }
    }
}
