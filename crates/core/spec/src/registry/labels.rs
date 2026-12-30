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
/// The label that names the owner of its book, for a wallet that has no index.
pub const OWN_LABEL: &str = "my vault";
/// The start of a label that names a wallet by its index, such as `Vault 0`. Such a label names only
/// the owner of its book, so a signed text that prints it names the signer.
pub const VAULT_LABEL_PREFIX: &str = "Vault ";

/// The name that a text prints for the own scope of its signer, at `own_scope_seeds` of the
/// signer. No book or list holds it, so a text that prints it names that scope.
pub const OWN_SCOPE_LABEL: &str = "my scope";

/// Whether `label` names only the owner of its book: [`VAULT_LABEL_PREFIX`] and digits in any case,
/// or [`OWN_LABEL`].
pub fn is_own_label(label: &str) -> bool {
    let (prefix, index) = label.split_at_checked(VAULT_LABEL_PREFIX.len()).unwrap_or_default();
    let vault =
        same_label(prefix, VAULT_LABEL_PREFIX) && !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit());

    vault || same_label(label, OWN_LABEL)
}

/// Whether `text` reads as an own label of a text: [`is_own_label`] or [`OWN_SCOPE_LABEL`], in any
/// case. A message refuses a string input that does, because it prints the same bytes.
pub fn reads_as_own_label(text: &str) -> bool {
    // Each own label starts with `m` or `v` in any case, so most texts end at their first byte.
    let starts_like_one =
        text.as_bytes().first().is_some_and(|first| matches!(first.to_ascii_lowercase(), b'm' | b'v'));

    starts_like_one && (is_own_label(text) || same_label(text, OWN_SCOPE_LABEL))
}

/// Whether a stored `label` of `address` reads as an own label that it is not: `my scope` for any
/// address, or an own label ([`is_own_label`]) for an address other than the book's `owner`. A book
/// written before such a label was reserved can hold one, and a reader treats it as no label.
pub fn imitates_own_label(address: &Address, label: &str, owner: &Address) -> bool {
    same_label(label, OWN_SCOPE_LABEL) || (is_own_label(label) && address != owner)
}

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

impl LabelV1 {
    /// An entry of the book of `book_owner`.
    pub fn new(
        book_owner: &Address,
        address: Address,
        kind: Index<LabelKinds>,
        label: &str,
    ) -> Result<Self, LabelError> {
        check_label_for_address(&address, label, Some(book_owner))?;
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
    OwnLabel,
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
            Self::OwnLabel => "\"Vault <n>\" or \"my vault\" names only the owner of its book",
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
/// `book_owner` owns the book or list that holds the label. A name from no book, such as an
/// implementation's, has none, so it can never be an own label ([`is_own_label`]).
pub fn check_label_for_address(address: &Address, label: &str, book_owner: Option<&Address>) -> Result<(), LabelError> {
    check_label(label)?;
    if label.eq_ignore_ascii_case("SOL") && *address != crate::values::mint::NATIVE_MINT {
        return Err(LabelError::ReservedLabel);
    }

    if is_own_label(label) && book_owner != Some(address) {
        return Err(LabelError::OwnLabel);
    }

    Ok(())
}

pub fn check_label(label: &str) -> Result<(), LabelError> {
    if label.is_empty() || label.len() > MAX_LABEL_LEN {
        return Err(LabelError::LabelLength);
    }

    let reserved = ["your vault", "none", OWN_SCOPE_LABEL];
    if reserved.iter().any(|word| label.eq_ignore_ascii_case(word)) {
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
        let owner = Address([9; 32]);
        let entry = |byte, label| LabelV1::new(&owner, Address([byte; 32]), Index::new(0), label).unwrap();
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
    fn an_entry_reads_as_its_label_in_any_case() {
        let entry = LabelV1::new(&Address([9; 32]), Address([1; 32]), Index::new(0), "BNKR").unwrap();

        assert!(entry.reads_as("BNKR"));
        assert!(entry.reads_as("bnkr"));
        assert!(!entry.reads_as("BNKR2"));
        assert!(!entry.reads_as("BNK"));
    }

    #[test]
    fn refuses_a_length_that_does_not_fit_the_counts() {
        let mut data =
            account(&[], &[LabelV1::new(&Address([9; 32]), Address([1; 32]), Index::new(0), "USDC").unwrap()]);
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
        assert_eq!(check_label("Your Vault"), Err(LabelError::ReservedLabel));
        assert_eq!(check_label("None"), Err(LabelError::ReservedLabel));
        assert_eq!(check_label("My Scope"), Err(LabelError::ReservedLabel));
        assert_eq!(check_label_for_address(&Address([2; 32]), "SOL", None), Err(LabelError::ReservedLabel));
        assert_eq!(check_label_for_address(&crate::values::mint::NATIVE_MINT, "SOL", None), Ok(()));
        assert_eq!(check_kind("kamino.vault"), Ok(()));
        assert_eq!(check_kind("Mint"), Err(LabelError::KindText));
    }

    #[test]
    fn my_vault_names_only_the_owner_of_its_book() {
        let [owner, other] = [Address([1; 32]), Address([2; 32])];

        for label in ["my vault", "My Vault", "MY VAULT"] {
            assert_eq!(check_label_for_address(&owner, label, Some(&owner)), Ok(()));
            assert_eq!(check_label_for_address(&other, label, Some(&owner)), Err(LabelError::OwnLabel));
            assert_eq!(check_label_for_address(&owner, label, None), Err(LabelError::OwnLabel));
            assert_eq!(LabelV1::new(&owner, other, Index::new(0), label), Err(LabelError::OwnLabel));
        }

        assert!(LabelV1::new(&owner, owner, Index::new(0), OWN_LABEL).is_ok());
        assert_eq!(check_label_for_address(&other, "my vaults", Some(&owner)), Ok(()));
    }

    /// A vault's label names only the owner of its book, in any case and with any digits.
    #[test]
    fn a_vault_label_names_only_the_owner_of_its_book() {
        let [owner, other] = [Address([1; 32]), Address([2; 32])];

        for label in ["Vault 0", "vault 12", "VAULT 255", "Vault 007"] {
            assert_eq!(check_label_for_address(&owner, label, Some(&owner)), Ok(()));
            assert_eq!(check_label_for_address(&other, label, Some(&owner)), Err(LabelError::OwnLabel));
            assert_eq!(check_label_for_address(&owner, label, None), Err(LabelError::OwnLabel));
        }

        for label in ["Vault", "Vault ", "Vault x", "Vaults 1", "Vault 1a"] {
            assert!(!is_own_label(label), "{label}");
        }
    }

    /// Each label that `imitates_own_label` finds is one that `check_label_for_address` refuses.
    #[test]
    fn a_stored_own_label_of_another_address_imitates_one() {
        let [owner, other] = [Address([1; 32]), Address([2; 32])];

        assert!(imitates_own_label(&owner, "My Scope", &owner));
        assert!(imitates_own_label(&other, "my vault", &owner));
        assert!(imitates_own_label(&other, "Vault 3", &owner));
        assert!(!imitates_own_label(&owner, "my vault", &owner));
        assert!(!imitates_own_label(&other, "Treasury", &owner));

        for (address, label) in [(owner, "My Scope"), (other, "my vault"), (other, "Vault 3")] {
            assert!(check_label_for_address(&address, label, Some(&owner)).is_err(), "{label}");
        }
    }

    #[test]
    fn a_text_reads_as_an_own_label_in_any_case() {
        for text in ["my vault", "MY SCOPE", "Vault 0", "vault 12"] {
            assert!(reads_as_own_label(text), "{text}");
        }

        for text in ["", "Bob", "my vaults", "Vault", "wallet", "Main scope"] {
            assert!(!reads_as_own_label(text), "{text}");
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
