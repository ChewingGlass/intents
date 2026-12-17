//! The arguments of the registry's `begin_intent`, read in place from its instruction data. The
//! planner writes them (`crates/sdk/planner/src/registry.rs`). The planner and the verifier read them
//! back, and `begin_inner_intent` reads the segment layout. One decoder here keeps the readers in
//! step with the layout.
//!
//! The data is Anchor's 8-byte discriminator, then the registry's `BeginIntentArgs` in borsh:
//! `intent`, `builder_roles`, `outputs`, `bumps` and `builder_bumps` as `Vec<u8>`, the 19-byte
//! segment layout, then the nested intents ([`NestedView`]). `begin_inner_intent` takes
//! [`InnerArgsView`].

#[cfg(not(target_os = "solana"))]
use alloc::vec::Vec;
use core::mem::size_of;

use super::cursor::ByteCursor;
use crate::wire::PodU16;
use crate::{Address, SpecError};

/// Anchor's instruction discriminator.
#[cfg(not(target_os = "solana"))]
pub const DISCRIMINATOR_LEN: usize = 8;

/// `rent_cap: u64`, the counts of guarded accounts and built instructions, whether `end_intent`
/// evaluates guards after them, then `expires_at: u64`.
pub const SEGMENT_LAYOUT_LEN: usize = 8 + 3 + 8;

const GUARDED_AT: usize = 8;
const BUILT_AT: usize = 9;
const ASSERTED_AT: usize = 10;

const _: () = assert!(GUARDED_AT < BUILT_AT && BUILT_AT < ASSERTED_AT && ASSERTED_AT < SEGMENT_LAYOUT_LEN);

/// `begin_intent`'s arguments, borrowed from its data.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyArgsView<'a> {
    pub intent: &'a [u8],
    pub builder_roles: &'a [u8],
    /// The interface's outputs, each in borsh.
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    pub layout: SegmentLayoutView<'a>,
    pub nested: NestedView<'a>,
}

/// The registry's `nested` and `builder_program_data`, whose accounts end the instruction's
/// accounts in that order. `nested` is `NestedIntents` in borsh inside a `Vec<u8>`, or empty for
/// none.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NestedView<'a> {
    pub output_intents: Vec<OutputIntentView<'a>>,
    /// The build that the recipe's builder checks, as a borsh `Vec<u8>` with its length, as the
    /// builder reads it. The stated intent's two indexes follow the output intents' accounts.
    pub stated_build: Option<&'a [u8]>,
    pub builder_program_data: AccountCount,
    /// The three fields as the data holds them.
    pub bytes: &'a [u8],
}

/// `begin_inner_intent`'s arguments before `unchecked_outputs`, borrowed from its data.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InnerArgsView<'a> {
    pub intent: &'a [u8],
    /// The interface's outputs, each in borsh.
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    pub layout: SegmentLayoutView<'a>,
    pub chain_len: AccountCount,
    /// `IndexedInstructions`, which the calling program runs.
    pub instructions: &'a [u8],
    pub nested: NestedView<'a>,
    pub labels: Option<LabelHintsView<'a>>,
}

/// The registry's `LabelHints`: the signer's label book and the entries of it that the text prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelHintsView<'a> {
    pub book: Address,
    pub entries: &'a [PodU16],
}

/// The registry's `OutputIntentArgsV1`.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputIntentView<'a> {
    pub accounts_len: AccountCount,
    pub chain_len: AccountCount,
    /// The rent payer's position in the accounts after the two indexes and the two versions.
    pub rent_payer: AccountSlot,
    pub intent: &'a [u8],
    /// The interface's outputs, each in borsh.
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    /// `IndexedInstructions`, which index the accounts after the two indexes and the two versions.
    pub instructions: &'a [u8],
}

/// A number of passed accounts that form one run, as the registry's `AccountCount` holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccountCount(u8);

impl AccountCount {
    pub const fn new(count: u8) -> Self {
        Self(count)
    }

    pub fn count(self) -> usize {
        usize::from(self.0)
    }

    /// The count of `len` accounts, or `None` when one byte cannot hold it.
    pub fn of_len(len: usize) -> Option<Self> {
        u8::try_from(len).ok().map(Self)
    }

    /// The run at the start of `accounts`, or `None` when `accounts` is shorter.
    pub fn first<T>(self, accounts: &[T]) -> Option<&[T]> {
        accounts.get(..self.count())
    }
}

/// The position of one account in a run of passed accounts, as the registry's `AccountSlot` holds
/// it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccountSlot(u8);

impl AccountSlot {
    pub const fn new(position: u8) -> Self {
        Self(position)
    }

    pub fn position(self) -> usize {
        usize::from(self.0)
    }
}

/// The segment layout of `begin_intent`: the rent cap, the guarded accounts, the built
/// instructions, whether the begin call writes guards for `end_intent`, and the expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentLayoutView<'a> {
    bytes: &'a [u8; SEGMENT_LAYOUT_LEN],
}

#[cfg(not(target_os = "solana"))]
impl<'a> VerifyArgsView<'a> {
    /// The whole data must be the arguments, with nothing after them.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        cursor.skip(DISCRIMINATOR_LEN)?;
        let intent = cursor.u32_vec()?;
        let builder_roles = cursor.u32_vec()?;
        let outputs = cursor.u32_vec()?;
        let bumps = cursor.u32_vec()?;
        let builder_bumps = cursor.u32_vec()?;
        let layout = SegmentLayoutView::from_bytes(cursor.array::<SEGMENT_LAYOUT_LEN>()?);
        let nested = NestedView::read(&mut cursor)?;

        if !cursor.rest().is_empty() {
            return Err(SpecError::LengthMismatch);
        }

        Ok(Self { intent, builder_roles, outputs, bumps, builder_bumps, layout, nested })
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> InnerArgsView<'a> {
    /// The arguments after the discriminator. `cursor` keeps what follows `labels`.
    pub fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        Ok(Self {
            intent: cursor.u32_vec()?,
            outputs: cursor.u32_vec()?,
            bumps: cursor.u32_vec()?,
            builder_bumps: cursor.u32_vec()?,
            layout: SegmentLayoutView::from_bytes(cursor.array::<SEGMENT_LAYOUT_LEN>()?),
            chain_len: AccountCount::new(cursor.byte()?),
            instructions: cursor.u32_vec()?,
            nested: NestedView::read(cursor)?,
            labels: cursor.option_tag()?.then(|| LabelHintsView::read(cursor)).transpose()?,
        })
    }
}

impl<'a> LabelHintsView<'a> {
    pub fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let book = Address(*cursor.array::<32>()?);
        let count = usize::try_from(cursor.u32()?).map_err(|_| SpecError::OutOfBounds)?;
        let len = count.checked_mul(size_of::<PodU16>()).ok_or(SpecError::OutOfBounds)?;
        let entries = bytemuck::try_cast_slice(cursor.take(len)?).map_err(|_| SpecError::Truncated)?;

        Ok(Self { book, entries })
    }
}

/// Reads past `nested` and `builder_program_data`, which only the registry reads in full.
pub fn skip_nested(cursor: &mut ByteCursor<'_, SpecError>) -> Result<(), SpecError> {
    cursor.u32_vec()?;

    cursor.byte().map(drop)
}

#[cfg(not(target_os = "solana"))]
impl<'a> NestedView<'a> {
    pub fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let start = cursor.rest();
        let encoded = cursor.u32_vec()?;
        let builder_program_data = AccountCount::new(cursor.byte()?);
        let (output_intents, stated_build) = match encoded.is_empty() {
            true => (Vec::new(), None),
            false => {
                let mut nested = ByteCursor::new(encoded, SpecError::Truncated);
                let count = nested.u32()?;
                let output_intents =
                    (0..count).map(|_| OutputIntentView::read(&mut nested)).collect::<Result<Vec<_>, _>>()?;
                let stated_build = nested.option_tag()?.then(|| with_length(&mut nested)).transpose()?;

                if !nested.rest().is_empty() {
                    return Err(SpecError::LengthMismatch);
                }

                (output_intents, stated_build)
            }
        };
        let read = start.len().checked_sub(cursor.rest().len()).ok_or(SpecError::Truncated)?;
        let bytes = start.get(..read).ok_or(SpecError::Truncated)?;

        Ok(Self { output_intents, stated_build, builder_program_data, bytes })
    }

    /// The stated intent's interface index and implementation index, or none.
    pub fn stated_indexes(&self) -> usize {
        match self.stated_build {
            None => 0,
            Some(_) => 2,
        }
    }

    /// How many accounts the nested intents take at the end of the instruction's accounts.
    pub fn accounts(&self) -> Result<usize, SpecError> {
        let fixed = self.stated_indexes().checked_add(self.builder_program_data.count());

        self.output_intents
            .iter()
            .try_fold(fixed.ok_or(SpecError::OutOfBounds)?, |total, output_intent| {
                total.checked_add(output_intent.accounts_len.count())
            })
            .ok_or(SpecError::OutOfBounds)
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> OutputIntentView<'a> {
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let &[accounts_len, chain_len, rent_payer] = cursor.array::<3>()?;

        Ok(Self {
            accounts_len: AccountCount::new(accounts_len),
            chain_len: AccountCount::new(chain_len),
            rent_payer: AccountSlot::new(rent_payer),
            intent: cursor.u32_vec()?,
            outputs: cursor.u32_vec()?,
            bumps: cursor.u32_vec()?,
            builder_bumps: cursor.u32_vec()?,
            instructions: cursor.u32_vec()?,
        })
    }
}

/// The next borsh `Vec<u8>`, its length included.
#[cfg(not(target_os = "solana"))]
fn with_length<'a>(cursor: &mut ByteCursor<'a, SpecError>) -> Result<&'a [u8], SpecError> {
    let start = cursor.rest();
    let bytes = cursor.u32_vec()?;

    start.get(..bytes.len().checked_add(4).ok_or(SpecError::OutOfBounds)?).ok_or(SpecError::Truncated)
}

impl<'a> SegmentLayoutView<'a> {
    pub fn from_bytes(bytes: &'a [u8; SEGMENT_LAYOUT_LEN]) -> Self {
        Self { bytes }
    }

    pub fn rent_cap_lamports(&self) -> u64 {
        let [a, b, c, d, e, f, g, h, ..] = *self.bytes;

        u64::from_le_bytes([a, b, c, d, e, f, g, h])
    }

    pub fn as_bytes(&self) -> &'a [u8; SEGMENT_LAYOUT_LEN] {
        self.bytes
    }

    pub fn guarded(&self) -> AccountCount {
        AccountCount::new(self.count(GUARDED_AT))
    }

    #[cfg(not(target_os = "solana"))]
    pub fn with_guarded(&self, count: AccountCount) -> [u8; SEGMENT_LAYOUT_LEN] {
        let mut bytes = *self.bytes;
        if let Some(slot) = bytes.get_mut(GUARDED_AT) {
            *slot = count.0;
        }

        bytes
    }

    pub fn built(&self) -> u8 {
        self.count(BUILT_AT)
    }

    /// Whether the begin call writes guards that `end_intent` evaluates, or `None` for a byte that
    /// is not a borsh `bool`.
    pub fn asserted(&self) -> Option<bool> {
        match self.count(ASSERTED_AT) {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub fn expires_at(&self) -> u64 {
        let [.., a, b, c, d, e, f, g, h] = *self.bytes;

        u64::from_le_bytes([a, b, c, d, e, f, g, h])
    }

    fn count(&self, at: usize) -> u8 {
        self.bytes.get(at).copied().unwrap_or_default()
    }
}

/// The fee payer, the rent payer, the two indexes, the two versions, the scratch account and the
/// System program of `begin_inner_intent`.
pub const INNER_FIXED_ACCOUNTS: usize = 8;

/// The inner intent policy for a signed text with a caller-selected label book.
pub const INNER_SIGNED_TEXT_POLICY: u8 = 2;
pub const INNER_PREVIEW_SIGNED_TEXT_POLICY: u8 = 3;

#[cfg(test)]
mod tests {
    extern crate std;

    use proptest::prelude::*;
    use std::vec::Vec;

    use super::*;

    fn borsh(bytes: &[u8]) -> Vec<u8> {
        [&u32::try_from(bytes.len()).unwrap().to_le_bytes()[..], bytes].concat()
    }

    fn output_intent(accounts_len: u8, intent: &[u8], outputs: &[u8]) -> Vec<u8> {
        let fields = [borsh(intent), borsh(outputs), borsh(b"b"), borsh(b""), borsh(b"ix")];

        [&[accounts_len, 1, 2][..], &fields.concat()].concat()
    }

    fn nested(output_intents: &[Vec<u8>], stated: Option<&[u8]>, builder_program_data: u8) -> Vec<u8> {
        let count = u32::try_from(output_intents.len()).unwrap().to_le_bytes();
        let stated = stated.map_or_else(|| std::vec![0], |build| [&[1][..], &borsh(build)].concat());
        let encoded = match output_intents.is_empty() && stated == [0] {
            true => Vec::new(),
            false => [&count[..], &output_intents.concat(), &stated].concat(),
        };

        [&borsh(&encoded)[..], &[builder_program_data]].concat()
    }

    fn data(parts: [&[u8]; 5], layout: [u8; SEGMENT_LAYOUT_LEN], nested: &[u8]) -> Vec<u8> {
        let [intent, roles, outputs, bumps, builder_bumps] = parts.map(borsh);

        [&[0u8; DISCRIMINATOR_LEN][..], &intent, &roles, &outputs, &bumps, &builder_bumps, &layout, nested].concat()
    }

    #[test]
    fn with_guarded_changes_only_the_guarded_count() {
        let bytes: [u8; SEGMENT_LAYOUT_LEN] = core::array::from_fn(|index| u8::try_from(index).unwrap() + 1);
        let changed = SegmentLayoutView::from_bytes(&bytes).with_guarded(AccountCount::new(200));

        assert_eq!(SegmentLayoutView::from_bytes(&changed).guarded(), AccountCount::new(200));
        assert!(changed.iter().zip(&bytes).enumerate().all(|(index, (new, old))| index == GUARDED_AT || new == old));
    }

    #[test]
    fn reads_each_argument_in_place() {
        let mut layout = [0u8; SEGMENT_LAYOUT_LEN];
        layout[..8].copy_from_slice(&2_039_280u64.to_le_bytes());
        layout[GUARDED_AT..=ASSERTED_AT].copy_from_slice(&[3, 4, 1]);
        layout[11..].copy_from_slice(&77u64.to_le_bytes());
        let bytes = data([b"intent", b"", b"out", b"b", b"bb"], layout, &nested(&[], None, 0));
        let args = VerifyArgsView::parse(&bytes).unwrap();

        assert_eq!((args.intent, args.bumps, args.builder_bumps), (&b"intent"[..], &b"b"[..], &b"bb"[..]));
        assert_eq!(args.outputs, b"out");
        assert_eq!([args.layout.guarded().count(), usize::from(args.layout.built())], [3, 4]);
        assert_eq!(args.layout.asserted(), Some(true));
        let mut other = layout;
        other[ASSERTED_AT] = 2;
        assert_eq!(SegmentLayoutView { bytes: &other }.asserted(), None);
        assert_eq!(args.layout.expires_at(), 77);
        assert_eq!(args.layout.rent_cap_lamports(), 2_039_280);
        assert_eq!(args.nested.accounts(), Ok(0));

        assert_eq!(VerifyArgsView::parse(&[bytes.as_slice(), &[0]].concat()), Err(SpecError::LengthMismatch));
    }

    #[test]
    fn nested_intents_read_back() {
        let written = nested(&[output_intent(9, b"first", b""), output_intent(5, b"lone", b"o")], Some(b"build"), 3);
        let bytes = data([b"", b"", b"", b"", b""], [0; SEGMENT_LAYOUT_LEN], &written);
        let args = VerifyArgsView::parse(&bytes).unwrap();
        let read: Vec<_> = args
            .nested
            .output_intents
            .iter()
            .map(|output_intent| (output_intent.accounts_len.count(), output_intent.intent))
            .collect();

        assert_eq!(read, [(9, &b"first"[..]), (5, &b"lone"[..])]);
        assert_eq!(args.nested.output_intents[1].outputs, b"o");
        assert_eq!(args.nested.stated_build, Some(borsh(b"build").as_slice()));
        assert_eq!(args.nested.bytes, written.as_slice());
        assert_eq!(args.nested.accounts(), Ok(9 + 5 + 2 + 3));
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..128)) {
            if let Ok(args) = VerifyArgsView::parse(&bytes) {
                let _ = args.nested.accounts();
            }
        }

        #[test]
        fn written_arguments_read_back(
            parts in proptest::array::uniform5(proptest::collection::vec(any::<u8>(), 0..24)),
            layout in proptest::array::uniform19(any::<u8>()),
            builder_program_data in any::<u8>(),
        ) {
            let [intent, roles, outputs, bumps, builder_bumps] = &parts;
            let written = nested(&[], None, builder_program_data);
            let bytes = data([intent, roles, outputs, bumps, builder_bumps], layout, &written);
            let args = VerifyArgsView::parse(&bytes).unwrap();

            prop_assert_eq!(args.intent, intent.as_slice());
            prop_assert_eq!(args.builder_roles, roles.as_slice());
            prop_assert_eq!(args.outputs, outputs.as_slice());
            prop_assert_eq!(args.nested.builder_program_data, AccountCount::new(builder_program_data));
            prop_assert_eq!(*args.layout.as_bytes(), layout);
        }
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// For symbolic arguments, the onchain readers of `begin_inner_intent`'s tail never panic, and
    /// each label hint that they return lies inside the bytes.
    #[kani::proof]
    #[kani::unwind(12)]
    fn the_nested_and_label_readers_never_panic() {
        let bytes: [u8; 10] = kani::any();
        let mut cursor = ByteCursor::new(&bytes, SpecError::Truncated);

        if skip_nested(&mut cursor).is_ok() {
            if let Ok(labels) = LabelHintsView::read(&mut cursor) {
                assert!(labels.entries.len() <= bytes.len());
            }
        }
    }
}
