//! The arguments of the registry's `begin_intent`, read in place from its instruction data. The
//! planner writes them (`crates/sdk/planner/src/registry.rs`). The planner and the verifier read them
//! back, and `begin_inner_intent` reads the segment layout. One decoder here keeps the readers in
//! step with the layout.
//!
//! The data is Anchor's 8-byte discriminator, then in borsh: `intent`, `builder_roles`, `outputs`,
//! `bumps`, `builder_bumps` as `Vec<u8>`, the 19-byte segment layout, then `flow` and `nested` as
//! `Vec<u8>`.

#[cfg(not(target_os = "solana"))]
use crate::SpecError;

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

/// This value cannot be a witness count in a transaction.
pub const BUILDER_PIN_ACCOUNTS: [u8; 4] = u32::MAX.to_le_bytes();

pub struct BuilderPinAccounts<'a> {
    pub count: usize,
    pub nested: &'a [u8],
}

impl<'a> BuilderPinAccounts<'a> {
    pub fn parse(nested: &'a [u8]) -> Option<Self> {
        let Some(after_marker) = nested.strip_prefix(&BUILDER_PIN_ACCOUNTS) else {
            return Some(Self { count: 0, nested });
        };
        let (&count, nested) = after_marker.split_first()?;

        (count != 0).then_some(Self { count: usize::from(count), nested })
    }
}

/// `begin_intent`'s arguments, borrowed from its data.
#[cfg(not(target_os = "solana"))]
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

#[cfg(not(target_os = "solana"))]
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
    /// accounts. `nested` is the registry's `NestedArgsV1` in borsh: each witness's header starts
    /// with its account count, and two indexes for each stated intent come last.
    pub fn witness_accounts(&self) -> Result<usize, SpecError> {
        let BuilderPinAccounts { count, nested } = BuilderPinAccounts::parse(self.nested).ok_or(SpecError::BadCode)?;

        if nested.is_empty() {
            return Ok(count);
        }

        let mut rest = nested;
        let witnesses = (0..vec_len(&mut rest)?).try_fold(0usize, |total, _| {
            let (&[accounts, _, _], tail) = rest.split_first_chunk::<3>().ok_or(SpecError::Truncated)?;
            rest = tail;
            (0..5).try_for_each(|_| vec_bytes(&mut rest).map(drop))?;
            (0..vec_len(&mut rest)?).try_for_each(|_| skip_step(&mut rest))?;

            total.checked_add(usize::from(accounts)).ok_or(SpecError::OutOfBounds)
        })?;
        let stated = match rest {
            [0] => 0,
            [1, stated_intents, build @ ..] if build.len() >= 4 => usize::from(*stated_intents).saturating_mul(2),
            _ => return Err(SpecError::BadCode),
        };

        witnesses.checked_add(stated).and_then(|total| total.checked_add(count)).ok_or(SpecError::OutOfBounds)
    }
}

/// One step of a witnessed flow: four header bytes and four `Vec<u8>`.
#[cfg(not(target_os = "solana"))]
fn skip_step(rest: &mut &[u8]) -> Result<(), SpecError> {
    *rest = rest.get(4..).ok_or(SpecError::Truncated)?;

    (0..4).try_for_each(|_| vec_bytes(rest).map(drop))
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

    #[cfg(not(target_os = "solana"))]
    pub fn with_guarded(&self, count: u8) -> [u8; SEGMENT_LAYOUT_LEN] {
        let mut bytes = *self.bytes;
        if let Some(slot) = bytes.get_mut(GUARDED_AT) {
            *slot = count;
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

/// The `u32` length that starts a borsh `Vec`.
#[cfg(not(target_os = "solana"))]
fn vec_len(rest: &mut &[u8]) -> Result<u32, SpecError> {
    let (len, tail) = rest.split_first_chunk::<4>().ok_or(SpecError::Truncated)?;
    *rest = tail;

    Ok(u32::from_le_bytes(*len))
}

/// The next borsh `Vec<u8>`: a `u32` length, then the bytes.
#[cfg(not(target_os = "solana"))]
fn vec_bytes<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], SpecError> {
    let len = usize::try_from(vec_len(rest)?).map_err(|_| SpecError::OutOfBounds)?;
    let (bytes, tail) = rest.split_at_checked(len).ok_or(SpecError::Truncated)?;
    *rest = tail;

    Ok(bytes)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn with_guarded_changes_only_the_guarded_count() {
        let bytes: [u8; SEGMENT_LAYOUT_LEN] = core::array::from_fn(|index| u8::try_from(index).unwrap() + 1);
        let changed = SegmentLayoutView::from_bytes(&bytes).with_guarded(200);

        assert_eq!(SegmentLayoutView::from_bytes(&changed).guarded(), 200);
        assert!(changed.iter().zip(&bytes).enumerate().all(|(index, (new, old))| index == GUARDED_AT || new == old));
    }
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
        let bytes = data([b"intent", b"", b"out", b"b", b"bb", b"", &[0, 0, 0, 0, 0]], layout);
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
