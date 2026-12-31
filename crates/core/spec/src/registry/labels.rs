//! A labels account of the registry (`DESIGN.md`, 4.5): a list of addresses, each with a label and a
//! kind. A user's book is the only source of labels in a signed message. An organization's lists only
//! suggest values to UIs, because a publisher that relabels an address could mislead a signer.
//!
//! allow-verbose: the registry program, the planner, and the CLI write and read this layout.
//! After the 8-byte discriminator come the fixed part, a `u32` length, the kinds, then the entries.
//! An entry names its kind by its index in the kinds. The entries are sorted by address, so a
//! reader finds an entry by binary search. A list holds at most [`MAX_LABELS`] entries.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

use crate::wire::pod::PodU32;
use crate::wire::region::{length_prefixed, Region};
use crate::wire::{text_offset, Index, LabelKinds, Reserved};
use crate::{Address, SpecError};

pub const LABELS_SEED: &[u8] = b"labels";
/// The SHA-256 of the empty name, the last seed of a user's own book.
pub const OWN_BOOK_NAME_HASH: [u8; 32] = [
    227, 176, 196, 66, 152, 252, 28, 20, 154, 251, 244, 200, 153, 111, 185, 36, 39, 174, 65, 228, 100, 155, 147, 76,
    164, 149, 153, 27, 120, 82, 184, 85,
];
/// The first 8 bytes of the SHA-256 of `account:LabelsV2`, as Anchor writes it. A list of
/// `LabelsV1` kept its entries unsorted, so it does not load.
pub const LABELS_DISCRIMINATOR: [u8; 8] = [66, 216, 161, 228, 157, 235, 55, 252];
pub const MAX_LABEL_LEN: usize = 30;
pub const MAX_KIND_LEN: usize = 31;
/// The most entries of a list. An add checks every label for one that it takes, which costs about
/// 145,000 compute units at 4,096 entries.
pub const MAX_LABELS: usize = 4096;

/// The fixed part. `owner` and `name_hash` are the seeds after `LABELS_SEED`. A user's book has
/// the user as both owner and authority, and the SHA-256 of the empty name.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct LabelsHeaderV1 {
    pub authority: Address,
    pub owner: Address,
    pub name_hash: [u8; 32],
    pub kind_count: u8,
    pub reserved: Reserved<3>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct KindV1 {
    #[text]
    pub text: [u8; MAX_KIND_LEN],
    pub len: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct LabelV1 {
    pub address: Address,
    #[text]
    pub label: [u8; MAX_LABEL_LEN],
    pub kind: Index<LabelKinds>,
    pub label_len: u8,
}

/// The discriminator, the fixed part, and the `u32` length of the kinds and entries, as in an Anchor `Slab`.
pub const HEADER_LEN: usize = text_offset(8 + core::mem::size_of::<LabelsHeaderV1>() + core::mem::size_of::<PodU32>());
pub const KIND_LEN: usize = core::mem::size_of::<KindV1>();
pub const ENTRY_LEN: usize = core::mem::size_of::<LabelV1>();

const _: () = {
    assert!(core::mem::size_of::<LabelsHeaderV1>() == 100);
    assert!(HEADER_LEN == 112);
    assert!(KIND_LEN == 32);
    assert!(ENTRY_LEN == 64);
};

impl KindV1 {
    pub fn new(text: &str) -> Result<Self, LabelError> {
        check_kind(text)?;
        let mut stored = [0; MAX_KIND_LEN];
        stored.get_mut(..text.len()).ok_or(LabelError::KindLength)?.copy_from_slice(text.as_bytes());

        Ok(Self { len: u8::try_from(text.len()).map_err(|_| LabelError::KindLength)?, text: stored })
    }

    pub fn text(&self) -> Result<&str, SpecError> {
        core::str::from_utf8(length_prefixed(&self.text, self.len)?).map_err(|_| SpecError::BadCode)
    }
}

/// The kind that an `in label book` limit admits. The limit's value is zero for any kind, or the 32
/// bytes of the [`KindV1`] of that kind, so the check compares the bytes and decodes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookLimit<'a> {
    AnyKind,
    Kind(&'a str),
}

impl<'a> BookLimit<'a> {
    /// Fails unless `value` is zero or the bytes that [`KindV1::new`] writes, so each kind has one value.
    pub fn parse(value: &'a [u8; 32]) -> Result<Self, LabelError> {
        if *value == [0; 32] {
            return Ok(Self::AnyKind);
        }

        let kind: &KindV1 = bytemuck::from_bytes(value);
        let text = kind.text().map_err(|_| LabelError::KindText)?;
        check_kind(text)?;

        Ok(Self::Kind(text))
    }

    pub fn value(&self) -> Result<[u8; 32], LabelError> {
        match self {
            Self::AnyKind => Ok([0; 32]),
            Self::Kind(text) => Ok(bytemuck::cast(KindV1::new(text)?)),
        }
    }
}

impl LabelV1 {
    pub fn new(address: Address, kind: Index<LabelKinds>, label: &str) -> Result<Self, LabelError> {
        check_label_for_address(&address, label)?;
        let mut stored = [0; MAX_LABEL_LEN];
        stored.get_mut(..label.len()).ok_or(LabelError::LabelLength)?.copy_from_slice(label.as_bytes());
        let label_len = u8::try_from(label.len()).map_err(|_| LabelError::LabelLength)?;

        Ok(Self { address, kind, label_len, label: stored })
    }

    pub fn label(&self) -> Result<&str, SpecError> {
        core::str::from_utf8(length_prefixed(&self.label, self.label_len)?).map_err(|_| SpecError::BadCode)
    }

    /// Whether the label reads as `label` ([`same_label`]). It compares the stored bytes and decodes
    /// nothing, because ASCII case folding is the same on bytes and on text.
    pub fn reads_as(&self, label: &str) -> bool {
        usize::from(self.label_len) == label.len()
            && self.label.get(..label.len()).is_some_and(|held| held.eq_ignore_ascii_case(label.as_bytes()))
    }
}

/// A labels account read in place, discriminator included.
#[derive(Clone, Copy)]
pub struct Labels<'a> {
    pub header: &'a LabelsHeaderV1,
    pub kinds: &'a [KindV1],
    pub entries: &'a [LabelV1],
}

impl<'a> Labels<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let region = Region::new(data);
        if region.slice(0, 8)? != LABELS_DISCRIMINATOR {
            return Err(SpecError::WrongKind);
        }

        Self::new(region.fixed(8)?, region.counted_tail(HEADER_LEN)?)
    }

    /// `tail` holds the kinds, then the entries.
    pub fn new(header: &'a LabelsHeaderV1, tail: &'a [u8]) -> Result<Self, SpecError> {
        if header.reserved != Reserved::ZERO {
            return Err(SpecError::NotCanonical);
        }

        let kinds_len = KIND_LEN.checked_mul(usize::from(header.kind_count)).ok_or(SpecError::OutOfBounds)?;
        let (kinds, entries) = tail.split_at_checked(kinds_len).ok_or(SpecError::LengthMismatch)?;

        Ok(Self {
            header,
            kinds: bytemuck::try_cast_slice(kinds).map_err(|_| SpecError::LengthMismatch)?,
            entries: bytemuck::try_cast_slice(entries).map_err(|_| SpecError::LengthMismatch)?,
        })
    }

    /// The position of the entry of `address`, or the position where its entry goes.
    pub fn find(&self, address: &Address) -> Result<usize, usize> {
        self.entries.binary_search_by(|entry| entry.address.0.cmp(&address.0))
    }

    /// The label of `address`, when the list holds one.
    pub fn label_of(&self, address: &Address) -> Option<&'a str> {
        let at = self.find(address).ok()?;

        self.entries.get(at)?.label().ok()
    }

    /// Whether the list holds `address` with the kind that the `in label book` value `kind` names
    /// ([`BookLimit`]). A zero value admits any kind.
    pub fn holds_with_kind(&self, address: &Address, kind: &[u8; 32]) -> bool {
        let Some(entry) = self.find(address).ok().and_then(|at| self.entries.get(at)) else { return false };

        *kind == [0; 32] || self.kinds.get(usize::from(entry.kind)).is_some_and(|held| bytemuck::bytes_of(held) == kind)
    }

    /// Fails unless each kind and each label pass the rules that `add_labels` checks, and each entry
    /// names a kind that the list holds. The registry writes only such lists, so a reader that gets a
    /// list from an RPC refuses any other.
    pub fn check(&self) -> Result<(), LabelError> {
        for kind in self.kinds {
            check_kind(kind.text().map_err(|_| LabelError::KindText)?)?;
        }

        for entry in self.entries {
            let label = entry.label().map_err(|_| LabelError::LabelText)?;
            check_label_for_address(&entry.address, label)?;
            if usize::from(entry.kind) >= self.kinds.len() {
                return Err(LabelError::KindText);
            }
        }

        Ok(())
    }

    pub fn kind(&self, entry: &LabelV1) -> Result<&'a str, SpecError> {
        self.kinds.get(usize::from(entry.kind)).ok_or(SpecError::BadIndex)?.text()
    }

    pub fn kind_index(&self, text: &str) -> Option<Index<LabelKinds>> {
        let position = self.kinds.iter().position(|kind| kind.text() == Ok(text))?;

        u8::try_from(position).ok().map(Index::new)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelError {
    LabelLength,
    LabelText,
    ReservedLabel,
    KindLength,
    KindText,
}

impl core::fmt::Display for LabelError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::LabelLength => "a label holds 1 to 30 characters",
            Self::LabelText => {
                "a label is printable ASCII without `|`, `{`, or `}`, and does not start or end with a space"
            }
            Self::ReservedLabel => "this label is reserved for use in intent messages",
            Self::KindLength => "a kind holds 1 to 31 characters",
            Self::KindText => "a kind holds lowercase letters, digits, and `.`, such as `kamino.vault`",
        })
    }
}

/// Whether another address of `holders` holds `label`. A list holds each label once, so that two
/// addresses never read the same, and an add of a taken label fails. A planner of adds checks its
/// order with it. The registry checks the same rule with [`LabelV1::reads_as`].
pub fn label_taken<'h>(holders: impl IntoIterator<Item = (Address, &'h str)>, address: &Address, label: &str) -> bool {
    holders.into_iter().any(|(holder, held)| holder != *address && same_label(held, label))
}

/// Labels that differ only in case, such as `BNKR` and `bnkr`, read as the same label.
pub fn same_label(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

/// A label is printable ASCII, so that no character looks like another, and holds no `|`, which
/// separates the parts of a message. At 30 characters it is shorter than any address.
pub fn check_label_for_address(address: &Address, label: &str) -> Result<(), LabelError> {
    check_label(label)?;

    // The renderer prints the native mint as `SOL`, so no other address can hold that label.
    if same_label(label, "SOL") && *address != crate::values::mint::NATIVE_MINT {
        return Err(LabelError::ReservedLabel);
    }

    Ok(())
}

pub fn check_label(label: &str) -> Result<(), LabelError> {
    if label.is_empty() || label.len() > MAX_LABEL_LEN {
        return Err(LabelError::LabelLength);
    }

    // A text prints `none` for an absent value, which is no address, so no entry can hold it.
    if same_label(label, "none") {
        return Err(LabelError::ReservedLabel);
    }

    let printable = crate::template::text::signable_literal(label.as_bytes());
    let trimmed = !label.starts_with(' ') && !label.ends_with(' ');

    match printable && trimmed {
        true => Ok(()),
        false => Err(LabelError::LabelText),
    }
}

pub fn check_kind(kind: &str) -> Result<(), LabelError> {
    if kind.is_empty() || kind.len() > MAX_KIND_LEN {
        return Err(LabelError::KindLength);
    }

    match kind.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.') {
        true => Ok(()),
        false => Err(LabelError::KindText),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_discriminator_is_the_one_of_labels_v2() {
        let digest = <sha2::Sha256 as sha2::Digest>::digest(b"account:LabelsV2");

        assert_eq!(digest.get(..8), Some(&super::LABELS_DISCRIMINATOR[..]));
    }

    #[test]
    fn the_own_book_name_hash_is_the_hash_of_the_empty_name() {
        assert_eq!(super::OWN_BOOK_NAME_HASH, <sha2::Sha256 as sha2::Digest>::digest(b"").as_slice());
    }

    use super::*;

    #[test]
    fn a_text_with_a_byte_past_its_length_refuses() {
        let kind = KindV1::new("wallet").unwrap();
        let mut stale = kind;
        stale.text[MAX_KIND_LEN - 1] = b'x';
        let long = KindV1 { len: u8::MAX, ..kind };

        assert_eq!(kind.text(), Ok("wallet"));
        assert_eq!(stale.text(), Err(SpecError::BadCode));
        assert_eq!(long.text(), Err(SpecError::BadCode));
    }

    #[test]
    fn layout_is_pinned() {
        assert_eq!(core::mem::size_of::<LabelsHeaderV1>(), 100);
        assert_eq!(KIND_LEN, 32);
        assert_eq!(ENTRY_LEN, 64);
    }

    fn account(kinds: &[KindV1], entries: &[LabelV1]) -> Vec<u8> {
        let header = LabelsHeaderV1 { kind_count: u8::try_from(kinds.len()).unwrap(), ..LabelsHeaderV1::default() };

        let tail = [bytemuck::cast_slice(kinds), bytemuck::cast_slice(entries)].concat();
        let len = u32::try_from(tail.len()).unwrap().to_le_bytes();

        [&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &len, &tail].concat()
    }

    #[test]
    fn finds_an_entry_by_its_address() {
        let entry = |byte, label| LabelV1::new(Address([byte; 32]), Index::new(0), label).unwrap();
        let data = account(&[KindV1::new("mint").unwrap()], &[entry(1, "USDC"), entry(3, "BONK")]);
        let labels = Labels::parse(&data).unwrap();

        assert_eq!(labels.find(&Address([1; 32])), Ok(0));
        assert_eq!(labels.find(&Address([2; 32])), Err(1));
        assert_eq!(labels.find(&Address([4; 32])), Err(2));
        assert_eq!(labels.label_of(&Address([3; 32])), Some("BONK"));
        assert_eq!(labels.label_of(&Address([2; 32])), None);
        assert_eq!(labels.kind(&labels.entries[0]), Ok("mint"));
    }

    #[test]
    fn a_book_limit_admits_an_entry_of_its_kind() {
        let kinds = ["wallet", "multisig"].map(|kind| KindV1::new(kind).unwrap());
        let entry = |byte, kind, label| LabelV1::new(Address([byte; 32]), Index::new(kind), label).unwrap();
        let data = account(&kinds, &[entry(1, 0, "Bob"), entry(2, 1, "Team"), entry(3, 2, "Lost")]);
        let labels = Labels::parse(&data).unwrap();
        let [wallet, multisig] = ["wallet", "multisig"].map(|kind| BookLimit::Kind(kind).value().unwrap());
        let any = BookLimit::AnyKind.value().unwrap();

        assert!(labels.holds_with_kind(&Address([1; 32]), &wallet));
        assert!(!labels.holds_with_kind(&Address([1; 32]), &multisig));
        assert!(labels.holds_with_kind(&Address([2; 32]), &multisig));
        assert!(!labels.holds_with_kind(&Address([3; 32]), &wallet));
        for byte in [1, 2, 3] {
            assert!(labels.holds_with_kind(&Address([byte; 32]), &any), "{byte}");
        }

        assert!(!labels.holds_with_kind(&Address([4; 32]), &any));
    }

    /// Each kind has one value, so two values never admit the same entries.
    #[test]
    fn a_book_limit_value_is_canonical() {
        let wallet = BookLimit::Kind("wallet").value().unwrap();
        assert_eq!(BookLimit::parse(&wallet), Ok(BookLimit::Kind("wallet")));
        assert_eq!(BookLimit::parse(&[0; 32]), Ok(BookLimit::AnyKind));

        let mut padded = wallet;
        padded[20] = 1;
        let mut long = wallet;
        long[31] = 32;
        let mut upper = wallet;
        upper[0] = b'W';
        for refused in [padded, long, upper, [1; 32]] {
            assert!(BookLimit::parse(&refused).is_err(), "{refused:?}");
        }

        assert!(BookLimit::Kind("Wallet").value().is_err());
    }

    #[test]
    fn an_entry_reads_as_its_label_in_any_case() {
        let entry = LabelV1::new(Address([1; 32]), Index::new(0), "BNKR").unwrap();

        assert!(entry.reads_as("BNKR"));
        assert!(entry.reads_as("bnkr"));
        assert!(!entry.reads_as("BNKR2"));
        assert!(!entry.reads_as("BNK"));
    }

    #[test]
    fn refuses_a_length_that_does_not_fit_the_counts() {
        let mut data = account(&[], &[LabelV1::new(Address([1; 32]), Index::new(0), "USDC").unwrap()]);
        data.push(0);

        assert!(Labels::parse(&data).is_err());
    }

    #[test]
    fn a_label_is_short_printable_ascii_without_separators() {
        assert_eq!(check_label("USDC"), Ok(()));
        assert_eq!(check_label("Kamino USDC vault"), Ok(()));
        assert_eq!(check_label(""), Err(LabelError::LabelLength));
        assert_eq!(check_label(&"A".repeat(31)), Err(LabelError::LabelLength));
        assert_eq!(check_label("USDC | real"), Err(LabelError::LabelText));
        assert_eq!(check_label("{inputs.x}"), Err(LabelError::LabelText));
        assert_eq!(check_label(" USDC"), Err(LabelError::LabelText));
        assert_eq!(check_label("USDС"), Err(LabelError::LabelText));
        assert_eq!(check_label("None"), Err(LabelError::ReservedLabel));
        assert_eq!(check_label_for_address(&Address([2; 32]), "SOL"), Err(LabelError::ReservedLabel));
        assert_eq!(check_label_for_address(&crate::values::mint::NATIVE_MINT, "SOL"), Ok(()));
        assert_eq!(check_kind("kamino.vault"), Ok(()));
        assert_eq!(check_kind("Mint"), Err(LabelError::KindText));
    }

    /// A label that names a wallet, such as `my vault` or `Vault 0`, is an ordinary label of any
    /// address.
    #[test]
    fn a_wallet_label_names_any_address() {
        for label in ["my vault", "Vault 0", "vault 12", "your vault", "Bunker 0"] {
            assert_eq!(check_label_for_address(&Address([2; 32]), label), Ok(()), "{label}");
        }
    }

    #[test]
    fn a_label_that_differs_only_in_case_is_taken() {
        let [bnkr, other] = [Address([1; 32]), Address([2; 32])];
        let held = [(bnkr, "BNKR")];

        assert!(label_taken(held, &other, "BNKR"));
        assert!(label_taken(held, &other, "bnkr"));
        assert!(!label_taken(held, &bnkr, "bnkr"));
        assert!(!label_taken(held, &other, "BNKR2"));
    }
}
