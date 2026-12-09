//! A labels account of the registry (`DESIGN.md`, 4.5): a list of addresses, each with a label and a
//! kind. A user's book is the only source of labels in a signed message. An organization's lists only
//! suggest values to UIs, because a publisher that relabels an address could mislead a signer.
//!
//! allow-verbose: the registry program, the planner, and the CLI write and read this layout.
//! After the 8-byte discriminator come the fixed part, the kinds, then the entries. An entry names
//! its kind by its index in the kinds. A new kind moves the entries by `KIND_LEN`, but no entry
//! index changes, so a hint stays valid.

use bytemuck::{Pod, Zeroable};

use crate::pod::PodU32;
use crate::region::Region;
use crate::{Address, SpecError};

pub const LABELS_SEED: &[u8] = b"labels";
/// The SHA-256 of the empty name, the last seed of a user's own book.
pub const OWN_BOOK_NAME_HASH: [u8; 32] = [
    227, 176, 196, 66, 152, 252, 28, 20, 154, 251, 244, 200, 153, 111, 185, 36, 39, 174, 65, 228, 100, 155, 147, 76,
    164, 149, 153, 27, 120, 82, 184, 85,
];
/// The first 8 bytes of the SHA-256 of `account:LabelsV1`, as Anchor writes it.
pub const LABELS_DISCRIMINATOR: [u8; 8] = [87, 209, 80, 56, 189, 153, 126, 248];
/// The label that a bunker's `open` wrote for the vault before vaults had indexes. Like a
/// [`VaultLabel`], it names only the owner of its book.
pub const OWN_LABEL: &str = "my vault";
/// The start of a [`VaultLabel`], before the vault's index.
pub const VAULT_LABEL_PREFIX: &str = "Vault ";
const VAULT_LABEL_CAPACITY: usize = 9;

/// A vault's label in its own book: [`VAULT_LABEL_PREFIX`] and the vault's index, such as
/// `Vault 0`. Such a label names only the owner of its book, so a signed text that prints it names
/// the signer. A bunker writes it when it adds the vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VaultLabel {
    bytes: [u8; VAULT_LABEL_CAPACITY],
    len: usize,
}

impl VaultLabel {
    pub fn of(vault_index: u8) -> Self {
        let digit = |value: u8| b'0'.saturating_add(value.checked_rem(10).unwrap_or(0));
        let tens = vault_index.checked_div(10).unwrap_or(0);
        let hundreds = vault_index.checked_div(100).unwrap_or(0);
        let [v, a, u, l, t, space] = *b"Vault ";
        let (digits, len) = match vault_index {
            0..=9 => ([digit(vault_index), 0, 0], 7),
            10..=99 => ([digit(tens), digit(vault_index), 0], 8),
            100.. => ([digit(hundreds), digit(tens), digit(vault_index)], 9),
        };
        let [first, second, third] = digits;

        Self { bytes: [v, a, u, l, t, space, first, second, third], len }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.bytes.get(..self.len).unwrap_or_default()).unwrap_or_default()
    }
}

/// Whether `label` names only the owner of its book: [`VAULT_LABEL_PREFIX`] and digits in any case,
/// or [`OWN_LABEL`].
pub fn is_own_label(label: &str) -> bool {
    let (prefix, index) = label.split_at_checked(VAULT_LABEL_PREFIX.len()).unwrap_or_default();
    let vault =
        same_label(prefix, VAULT_LABEL_PREFIX) && !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit());

    vault || same_label(label, OWN_LABEL)
}
pub const MAX_LABEL_LEN: usize = 30;
pub const MAX_KIND_LEN: usize = 31;
pub const MAX_KINDS: usize = 255;

/// The fixed part. `owner` and `name_hash` are the seeds after `LABELS_SEED`. A user's book has
/// the user as both owner and authority, and the SHA-256 of the empty name.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct LabelsHeaderV1 {
    pub authority: Address,
    pub owner: Address,
    pub name_hash: [u8; 32],
    pub kind_count: u8,
    pub count: PodU32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct KindV1 {
    pub len: u8,
    pub text: [u8; MAX_KIND_LEN],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct LabelV1 {
    pub address: Address,
    /// The index of the entry's kind.
    pub kind: u8,
    pub label_len: u8,
    pub label: [u8; MAX_LABEL_LEN],
}

pub const HEADER_LEN: usize = 8 + core::mem::size_of::<LabelsHeaderV1>();
pub const KIND_LEN: usize = core::mem::size_of::<KindV1>();
pub const ENTRY_LEN: usize = core::mem::size_of::<LabelV1>();

impl KindV1 {
    pub fn new(text: &str) -> Result<Self, LabelError> {
        check_kind(text)?;
        let mut stored = [0; MAX_KIND_LEN];
        stored.get_mut(..text.len()).ok_or(LabelError::KindLength)?.copy_from_slice(text.as_bytes());

        Ok(Self { len: u8::try_from(text.len()).map_err(|_| LabelError::KindLength)?, text: stored })
    }

    pub fn text(&self) -> Result<&str, SpecError> {
        let bytes = self.text.get(..usize::from(self.len)).ok_or(SpecError::OutOfBounds)?;

        core::str::from_utf8(bytes).map_err(|_| SpecError::BadCode)
    }
}

impl LabelV1 {
    /// An entry of the book of `book_owner`.
    pub fn new(book_owner: &Address, address: Address, kind: u8, label: &str) -> Result<Self, LabelError> {
        check_label_for_address(&address, label, Some(book_owner))?;
        let mut stored = [0; MAX_LABEL_LEN];
        stored.get_mut(..label.len()).ok_or(LabelError::LabelLength)?.copy_from_slice(label.as_bytes());
        let label_len = u8::try_from(label.len()).map_err(|_| LabelError::LabelLength)?;

        Ok(Self { address, kind, label_len, label: stored })
    }

    pub fn label(&self) -> Result<&str, SpecError> {
        let bytes = self.label.get(..usize::from(self.label_len)).ok_or(SpecError::OutOfBounds)?;

        core::str::from_utf8(bytes).map_err(|_| SpecError::BadCode)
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

        let header: &LabelsHeaderV1 = region.fixed(8)?;
        let kinds_len = KIND_LEN.checked_mul(usize::from(header.kind_count)).ok_or(SpecError::OutOfBounds)?;
        let entries_len = ENTRY_LEN
            .checked_mul(usize::try_from(header.count.get()).map_err(|_| SpecError::OutOfBounds)?)
            .ok_or(SpecError::OutOfBounds)?;
        let entries_start = HEADER_LEN.checked_add(kinds_len).ok_or(SpecError::OutOfBounds)?;

        if entries_start.checked_add(entries_len) != Some(data.len()) {
            return Err(SpecError::LengthMismatch);
        }

        let kinds =
            bytemuck::try_cast_slice(region.slice(HEADER_LEN, kinds_len)?).map_err(|_| SpecError::OutOfBounds)?;
        let entries =
            bytemuck::try_cast_slice(region.slice(entries_start, entries_len)?).map_err(|_| SpecError::OutOfBounds)?;

        Ok(Self { header, kinds, entries })
    }

    /// The entry at `index` when it labels `address`. A hint that names another entry finds nothing.
    pub fn hinted(&self, index: u16, address: &Address) -> Option<&'a LabelV1> {
        self.entries.get(usize::from(index)).filter(|entry| entry.address == *address)
    }

    /// The label of the hinted entry that names `address`. `hints` are a check's hints, each a
    /// little-endian `u16`, which the registry reads and refuses when bytes are left over.
    pub fn hinted_label(&self, hints: &[u8], address: &Address) -> Option<&'a str> {
        let (hints, _) = hints.as_chunks::<2>();

        hints
            .iter()
            .find_map(|hint| self.hinted(u16::from_le_bytes(*hint), address))
            .and_then(|entry| entry.label().ok())
    }

    pub fn find(&self, address: &Address) -> Option<(u16, &'a LabelV1)> {
        let position = self.entries.iter().position(|entry| entry.address == *address)?;

        Some((u16::try_from(position).ok()?, self.entries.get(position)?))
    }

    pub fn kind(&self, entry: &LabelV1) -> Result<&'a str, SpecError> {
        self.kinds.get(usize::from(entry.kind)).ok_or(SpecError::BadIndex)?.text()
    }

    pub fn kind_index(&self, text: &str) -> Option<u8> {
        let position = self.kinds.iter().position(|kind| kind.text() == Ok(text))?;

        u8::try_from(position).ok()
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
            Self::OwnLabel => "\"Vault <n>\" and \"my vault\" name only the owner of their book",
            Self::KindLength => "a kind holds 1 to 31 characters",
            Self::KindText => "a kind holds lowercase letters, digits, and `.`, such as `kamino.vault`",
        })
    }
}

/// Whether another address of `holders` holds `label`. A list holds each label once, so that two
/// addresses never read the same, and an add of a taken label fails. The registry checks it at each
/// add, and a planner of adds checks its order with it.
pub fn label_taken<'h>(holders: impl IntoIterator<Item = (Address, &'h str)>, address: &Address, label: &str) -> bool {
    holders.into_iter().any(|(holder, held)| holder != *address && same_label(held, label))
}

/// Labels that differ only in case, such as `BNKR` and `bnkr`, read as the same label.
pub fn same_label(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

/// Whether two of `names` hold the same label for different addresses. A list written before
/// [`label_taken`] compared case can hold such a pair.
pub fn repeats_a_label<'n>(names: impl IntoIterator<Item = (Address, &'n str)> + Clone) -> bool {
    names.clone().into_iter().enumerate().any(|(at, (address, label))| {
        label_taken(names.clone().into_iter().skip(at.saturating_add(1)), &address, label)
    })
}

/// A label is printable ASCII, so that no character looks like another, and holds no `|`, which
/// separates the parts of a message. At 30 characters it is shorter than any address.
/// `book_owner` owns the book or list that holds the label. A name from no book, such as an
/// implementation's, has none, so it can never be an own label ([`is_own_label`]).
pub fn check_label_for_address(address: &Address, label: &str, book_owner: Option<&Address>) -> Result<(), LabelError> {
    check_label(label)?;
    if label.eq_ignore_ascii_case("SOL") && *address != crate::mint::NATIVE_MINT {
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

    if label.eq_ignore_ascii_case("your vault") || label.eq_ignore_ascii_case("none") {
        return Err(LabelError::ReservedLabel);
    }

    let printable = crate::text::signable_literal(label.as_bytes());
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
    fn the_own_book_name_hash_is_the_hash_of_the_empty_name() {
        assert_eq!(super::OWN_BOOK_NAME_HASH, <sha2::Sha256 as sha2::Digest>::digest(b"").as_slice());
    }

    use super::*;

    #[test]
    fn layout_is_pinned() {
        assert_eq!(core::mem::size_of::<LabelsHeaderV1>(), 101);
        assert_eq!(KIND_LEN, 32);
        assert_eq!(ENTRY_LEN, 64);
    }

    fn account(kinds: &[KindV1], entries: &[LabelV1]) -> Vec<u8> {
        let header = LabelsHeaderV1 {
            kind_count: u8::try_from(kinds.len()).unwrap(),
            count: PodU32::new(u32::try_from(entries.len()).unwrap()),
            ..LabelsHeaderV1::default()
        };

        [
            &LABELS_DISCRIMINATOR[..],
            bytemuck::bytes_of(&header),
            bytemuck::cast_slice(kinds),
            bytemuck::cast_slice(entries),
        ]
        .concat()
    }

    #[test]
    fn reads_an_entry_by_its_hint() {
        let usdc = Address([1; 32]);
        let data =
            account(&[KindV1::new("mint").unwrap()], &[LabelV1::new(&Address([9; 32]), usdc, 0, "USDC").unwrap()]);
        let labels = Labels::parse(&data).unwrap();
        let entry = labels.hinted(0, &usdc).unwrap();

        assert_eq!(entry.label(), Ok("USDC"));
        assert_eq!(labels.kind(entry), Ok("mint"));
        assert!(labels.hinted(0, &Address([2; 32])).is_none());
        assert!(labels.hinted(1, &usdc).is_none());
        assert_eq!(labels.hinted_label(&[1, 0, 0, 0], &usdc), Some("USDC"));
        assert_eq!(labels.hinted_label(&[1, 0], &usdc), None);
        assert_eq!(labels.hinted_label(&[], &usdc), None);
    }

    #[test]
    fn refuses_a_length_that_does_not_fit_the_counts() {
        let mut data = account(&[], &[LabelV1::new(&Address([9; 32]), Address([1; 32]), 0, "USDC").unwrap()]);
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
        assert_eq!(check_label_for_address(&Address([2; 32]), "SOL", None), Err(LabelError::ReservedLabel));
        assert_eq!(check_label_for_address(&crate::mint::NATIVE_MINT, "SOL", None), Ok(()));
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
            assert_eq!(LabelV1::new(&owner, other, 0, label), Err(LabelError::OwnLabel));
        }

        assert!(LabelV1::new(&owner, owner, 0, OWN_LABEL).is_ok());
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

        let labels = [0, 9, 10, 99, 100, 255].map(|index| VaultLabel::of(index));
        let texts = labels.iter().map(VaultLabel::as_str).collect::<std::vec::Vec<_>>();
        assert_eq!(texts, ["Vault 0", "Vault 9", "Vault 10", "Vault 99", "Vault 100", "Vault 255"]);
        assert!(labels.iter().all(|label| is_own_label(label.as_str())));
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

    #[test]
    fn finds_a_label_that_two_addresses_hold() {
        let [bnkr, other] = [Address([1; 32]), Address([2; 32])];

        assert!(repeats_a_label([(bnkr, "BNKR"), (other, "bnkr")]));
        assert!(!repeats_a_label([(bnkr, "BNKR"), (other, "solflare-main")]));
        assert!(!repeats_a_label([(bnkr, "BNKR"), (bnkr, "bnkr")]));
    }
}
