//! The arguments of the registry's `begin_intent`, read in place from its instruction data. The
//! planner writes them (`crates/planner/src/registry.rs`), and a program that runs an intent by
//! CPI reads them back into the arguments of `begin_inner_intent`. One decoder here keeps the readers
//! in step with the layout.
//!
//! The data is Anchor's 8-byte discriminator, then in borsh: `intent`, `builder_roles`, `outputs`,
//! `bumps`, `builder_bumps` as `Vec<u8>`, the 19-byte segment layout, then `flow` and `nested` as
//! `Vec<u8>`.

use crate::builder::IndexedInstructions;
use crate::{Address, SpecError};

/// Anchor's instruction discriminator.
pub const DISCRIMINATOR_LEN: usize = 8;

/// `rent_cap: u64`, the counts of guarded accounts and built instructions, whether `end_intent`
/// evaluates guards after them, then `expires_at: u64`.
pub const SEGMENT_LAYOUT_LEN: usize = 8 + 3 + 8;

const GUARDED_AT: usize = 8;
const BUILT_AT: usize = 9;
const ASSERTED_AT: usize = 10;

/// The byte of the segment layout as the off-chain planner and check client write it. `Returned`
/// names guards in a check's return data, which no program reads. The programs read
/// [`SegmentLayoutView::asserted`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotPlace {
    /// The intent turns its assertions off.
    Off,
    Account,
    Returned,
}

impl SnapshotPlace {
    pub fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::Off),
            1 => Some(Self::Account),
            2 => Some(Self::Returned),
            _ => None,
        }
    }

    pub fn byte(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Account => 1,
            Self::Returned => 2,
        }
    }
}

/// `begin_intent`'s arguments, borrowed from its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifyArgsView<'a> {
    pub intent: &'a [u8],
    pub builder_roles: &'a [u8],
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    pub layout: SegmentLayoutView<'a>,
    /// A flow step's position, then the flow's intent, or empty.
    pub flow: &'a [u8],
    /// The witness of each intent output, whose accounts end the instruction's accounts.
    pub nested: &'a [u8],
}

/// The segment layout of `begin_intent`: the rent cap, the guarded accounts, the built
/// instructions, whether the begin call writes guards for `end_intent`, and the expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentLayoutView<'a> {
    bytes: &'a [u8; SEGMENT_LAYOUT_LEN],
}

impl<'a> VerifyArgsView<'a> {
    /// The whole data must be the arguments, with nothing after them.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut rest = data.get(DISCRIMINATOR_LEN..).ok_or(SpecError::Truncated)?;
        let intent = vec_bytes(&mut rest)?;
        let builder_roles = vec_bytes(&mut rest)?;
        let outputs = vec_bytes(&mut rest)?;
        let bumps = vec_bytes(&mut rest)?;
        let builder_bumps = vec_bytes(&mut rest)?;
        let (layout, tail) = rest.split_first_chunk::<SEGMENT_LAYOUT_LEN>().ok_or(SpecError::Truncated)?;
        rest = tail;
        let flow = vec_bytes(&mut rest)?;
        let nested = vec_bytes(&mut rest)?;

        if !rest.is_empty() {
            return Err(SpecError::LengthMismatch);
        }

        let layout = SegmentLayoutView::from_bytes(layout);

        Ok(Self { intent, builder_roles, outputs, bumps, builder_bumps, layout, flow, nested })
    }

    /// Whether the intent is a step of a flow, whose context `begin_intent` reads from accounts
    /// after the guarded ones.
    pub fn is_flow_step(&self) -> bool {
        !self.flow.is_empty()
    }

    /// How many accounts the witnesses of the intent outputs take at the end of the instruction's
    /// accounts: each witness's header starts with its account count, six `Vec<u8>` follow the
    /// header, and two indexes for each stated intent come last.
    pub fn witness_accounts(&self) -> Result<usize, SpecError> {
        let Some((&count, mut rest)) = self.nested.split_first() else { return Ok(0) };

        let witnesses = (0..count).try_fold(0usize, |total, _| {
            let (&[accounts, _, _], tail) = rest.split_first_chunk::<3>().ok_or(SpecError::Truncated)?;
            rest = (0..6).try_fold(tail, |mut tail, _| vec_bytes(&mut tail).map(|_| tail))?;

            total.checked_add(usize::from(accounts)).ok_or(SpecError::OutOfBounds)
        })?;
        let stated = match rest {
            [0] => 0,
            [stated_intents, build @ ..] if build.len() >= 4 => usize::from(*stated_intents).saturating_mul(2),
            _ => return Err(SpecError::BadCode),
        };

        witnesses.checked_add(stated).ok_or(SpecError::OutOfBounds)
    }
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

    pub fn guarded(&self) -> u8 {
        self.count(GUARDED_AT)
    }

    pub fn built(&self) -> u8 {
        self.count(BUILT_AT)
    }

    /// The layout's byte as a [`SnapshotPlace`], or `None` for a byte that names no place.
    pub fn snapshot_place(&self) -> Option<SnapshotPlace> {
        SnapshotPlace::from_byte(self.count(ASSERTED_AT))
    }

    /// The layout with the byte of `place`.
    pub fn with_snapshot_place(&self, place: SnapshotPlace) -> [u8; SEGMENT_LAYOUT_LEN] {
        let mut layout = *self.bytes;
        if let Some(byte) = layout.get_mut(ASSERTED_AT) {
            *byte = place.byte();
        }

        layout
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

/// The indexed instructions that `begin_inner_intent` verifies for a CPI caller. They index the
/// accounts after the check's eight fixed accounts, which end with the scratch account and the
/// System program.
pub struct CheckedInstructions<'a> {
    pub accounts: &'a [Address],
    pub instructions: IndexedInstructions<'a>,
}

impl<'a> CheckedInstructions<'a> {
    pub fn parse(check: &'a [u8], accounts: &'a [Address]) -> Result<Self, SpecError> {
        let mut rest = check.get(DISCRIMINATOR_LEN..).ok_or(SpecError::Truncated)?;
        for _ in 0..4 {
            vec_bytes(&mut rest)?;
        }

        let (_, tail) = rest.split_first_chunk::<SEGMENT_LAYOUT_LEN>().ok_or(SpecError::Truncated)?;
        let accounts = accounts.get(INNER_FIXED_ACCOUNTS..).ok_or(SpecError::BadIndex)?;
        let (_, mut rest) = tail.split_first().ok_or(SpecError::Truncated)?;
        let instructions = IndexedInstructions::parse(vec_bytes(&mut rest)?)?;

        Ok(Self { accounts, instructions })
    }

    pub fn address(&self, index: u8) -> Result<Address, SpecError> {
        self.accounts.get(usize::from(index)).copied().ok_or(SpecError::BadIndex)
    }
}

/// The fee payer, the rent payer, the two indexes, the two versions, the scratch account and the
/// System program of `begin_inner_intent`.
pub const INNER_FIXED_ACCOUNTS: usize = 8;

/// The next borsh `Vec<u8>`: a `u32` length, then the bytes.
fn vec_bytes<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], SpecError> {
    let (len, tail) = rest.split_first_chunk::<4>().ok_or(SpecError::Truncated)?;
    let len = usize::try_from(u32::from_le_bytes(*len)).map_err(|_| SpecError::OutOfBounds)?;
    let (bytes, tail) = tail.split_at_checked(len).ok_or(SpecError::Truncated)?;
    *rest = tail;

    Ok(bytes)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use proptest::prelude::*;
    use std::vec::Vec;

    fn borsh(bytes: &[u8]) -> Vec<u8> {
        [&u32::try_from(bytes.len()).unwrap().to_le_bytes()[..], bytes].concat()
    }

    fn data(parts: [&[u8]; 7], layout: [u8; SEGMENT_LAYOUT_LEN]) -> Vec<u8> {
        let [intent, roles, outputs, bumps, builder_bumps, flow, nested] = parts.map(borsh);

        [&[0u8; DISCRIMINATOR_LEN][..], &intent, &roles, &outputs, &bumps, &builder_bumps, &layout, &flow, &nested]
            .concat()
    }

    #[test]
    fn reads_each_argument_in_place() {
        let mut layout = [0u8; SEGMENT_LAYOUT_LEN];
        layout[..8].copy_from_slice(&2_039_280u64.to_le_bytes());
        layout[GUARDED_AT..=ASSERTED_AT].copy_from_slice(&[3, 4, 1]);
        layout[11..].copy_from_slice(&77u64.to_le_bytes());
        let bytes = data([b"intent", b"", b"out", b"b", b"bb", b"", &[0, 0]], layout);
        let args = VerifyArgsView::parse(&bytes).unwrap();

        assert_eq!(
            (args.intent, args.outputs, args.bumps, args.builder_bumps),
            (&b"intent"[..], &b"out"[..], &b"b"[..], &b"bb"[..])
        );
        assert_eq!([args.layout.guarded(), args.layout.built()], [3, 4]);
        assert_eq!(args.layout.asserted(), Some(true));
        let mut other = layout;
        other[ASSERTED_AT] = 2;
        assert_eq!(SegmentLayoutView { bytes: &other }.asserted(), None);
        assert_eq!(args.layout.expires_at(), 77);
        assert_eq!(args.layout.rent_cap_lamports(), 2_039_280);
        assert!(!args.is_flow_step());
        assert_eq!(args.witness_accounts(), Ok(0));

        let flow_step = data([b"", b"", b"", b"", b"", &[1, 9], &[]], layout);
        assert!(VerifyArgsView::parse(&flow_step).unwrap().is_flow_step());
        assert_eq!(VerifyArgsView::parse(&[bytes.as_slice(), &[0]].concat()), Err(SpecError::LengthMismatch));
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..128)) {
            if let Ok(args) = VerifyArgsView::parse(&bytes) {
                let _ = args.witness_accounts();
            }
        }

        #[test]
        fn written_arguments_read_back(
            parts in proptest::array::uniform7(proptest::collection::vec(any::<u8>(), 0..24)),
            layout in proptest::array::uniform19(any::<u8>()),
        ) {
            let [intent, roles, outputs, bumps, builder_bumps, flow, nested] = &parts;
            let bytes = data([intent, roles, outputs, bumps, builder_bumps, flow, nested], layout);
            let args = VerifyArgsView::parse(&bytes).unwrap();

            prop_assert_eq!(args.intent, intent.as_slice());
            prop_assert_eq!(args.builder_roles, roles.as_slice());
            prop_assert_eq!(args.flow, flow.as_slice());
            prop_assert_eq!(args.nested, nested.as_slice());
            prop_assert_eq!(*args.layout.as_bytes(), layout);
        }
    }
}
