//! Commitments for bunker registrations and private spends (`DESIGN.md`, 4.17).
//! The circuits are in `circuits/`:
//!
//! - `bunker-register` proves that a user tree leaf holds the owner's key and the nullifier key of
//!   the owner's own derivation signature.
//! - `bunker-spend-small` and `bunker-spend-large` prove that a registered owner signed a text, and
//!   owns every note that one spend consumes and creates, but a transfer's output to the recipient
//!   that the statement names.
//!
//! A program renders the text itself and recomputes its commitment with the `sol_poseidon` syscall,
//! so a proof can be for no other text. The text is padded with spaces to [`SMALL_TEXT`] bytes, or
//! to [`LARGE_TEXT`] when it is longer. The commitment packs each 24 bytes, after 8 zero bytes, into
//! a big-endian field element, and folds 12 elements, then the result and up to 11 more.

#![no_std]

use solana_poseidon::{hashv, Endianness, Parameters};

#[cfg(any(test, feature = "test-verifiers"))]
pub mod test_verifiers;

pub const SMALL_TEXT: usize = 552;
/// A spend's recovery records: the asset, the amount, and the blinding of each of 4 output slots.
pub const RECOVERY_FIELDS: usize = 12;
pub const LARGE_TEXT: usize = 1_224;
const ELEMENT_TEXT: usize = 24;
const LARGE_ELEMENTS: usize = LARGE_TEXT.div_euclid(ELEMENT_TEXT);
const FIRST_FOLD: usize = 12;
const NEXT_FOLD: usize = 11;
/// The tag of a Solana owner's identity, as the pool hashes one.
const SOLANA_OWNER_TAG: u8 = 0x53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofError {
    /// The text is longer than the large circuit signs.
    TextTooLong,
    /// The syscall refused a hash.
    Hash,
    /// The proof does not hold for this statement.
    Refused,
}

/// The size of a text of `len` bytes after its padding: the size of the circuit that signs it.
pub fn padded_size(len: usize) -> Result<usize, ProofError> {
    match len {
        len if len <= SMALL_TEXT => Ok(SMALL_TEXT),
        len if len <= LARGE_TEXT => Ok(LARGE_TEXT),
        _ => Err(ProofError::TextTooLong),
    }
}

/// A text padded with spaces to the size of the circuit that signs it, which is what the owner's
/// wallet signs. [`PaddedText::of`] is its one constructor.
pub struct PaddedText {
    bytes: [u8; LARGE_TEXT],
    size: usize,
}

impl PaddedText {
    pub fn of(text: &[u8]) -> Result<Self, ProofError> {
        let size = padded_size(text.len())?;
        let mut bytes = [b' '; LARGE_TEXT];
        bytes.get_mut(..text.len()).ok_or(ProofError::TextTooLong)?.copy_from_slice(text);

        Ok(Self { bytes, size })
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.size).unwrap_or_default()
    }
}

/// The circuit's public text commitment of `text`, little-endian as a Groth16 verifier takes it.
pub fn text_commitment(text: &[u8]) -> Result<[u8; 32], ProofError> {
    let count = padded_size(text.len())?.div_euclid(ELEMENT_TEXT);
    let mut elements = [[0u8; 32]; LARGE_ELEMENTS];
    let elements = elements.get_mut(..count).ok_or(ProofError::TextTooLong)?;

    let mut chunks = text.chunks(ELEMENT_TEXT);
    for element in elements.iter_mut() {
        let (_, text_part) = element.split_at_mut(32 - ELEMENT_TEXT);
        text_part.fill(b' ');
        if let Some(chunk) = chunks.next() {
            text_part.get_mut(..chunk.len()).ok_or(ProofError::TextTooLong)?.copy_from_slice(chunk);
        }
    }

    let (first, rest) = elements.split_at(FIRST_FOLD);
    let mut commitment = poseidon(first.iter().map(|element| element.as_slice()))?;
    for chunk in rest.chunks(NEXT_FOLD) {
        let previous = commitment;
        commitment =
            poseidon(core::iter::once(previous.as_slice()).chain(chunk.iter().map(|element| element.as_slice())))?;
    }

    Ok(little_endian(&commitment))
}

/// The pool's identity of a Solana owner's key: the key, tagged, as two field elements of 31 and
/// 2 bytes, hashed.
pub fn identity(owner: &[u8; 32]) -> Result<[u8; 32], ProofError> {
    let mut high = [0u8; 32];
    let mut low = [0u8; 32];
    let (key_high, key_low) = owner.split_at(30);
    let (_, high_part) = high.split_at_mut(1);
    let (tag, key_part) = high_part.split_at_mut(1);
    tag.copy_from_slice(&[SOLANA_OWNER_TAG]);
    key_part.copy_from_slice(key_high);
    let (_, low_part) = low.split_at_mut(30);
    low_part.copy_from_slice(key_low);

    poseidon([high.as_slice(), low.as_slice()].into_iter())
}

/// The pool's owner hash of a Solana key with a nullifier key: their identity and the nullifier key,
/// hashed.
pub fn owner_hash(owner: &[u8; 32], nullifier_pubkey: &[u8; 32]) -> Result<[u8; 32], ProofError> {
    let identity = identity(owner)?;

    poseidon([identity.as_slice(), nullifier_pubkey.as_slice()].into_iter())
}

/// A node of the user tree: circom's Poseidon of its two children, big-endian.
pub fn tree_node(left: &[u8; 32], right: &[u8; 32]) -> Result<[u8; 32], ProofError> {
    poseidon([left.as_slice(), right.as_slice()].into_iter())
}

/// The hash of a spend's recovery records: three big-endian field elements for each of the
/// circuit's four output slots, zero for an unused slot.
pub fn recovery_hash(records: &[[u8; 32]; RECOVERY_FIELDS]) -> Result<[u8; 32], ProofError> {
    poseidon(records.iter().map(|record| record.as_slice()))
}

/// circom's Poseidon of up to 12 big-endian field elements, through the syscall.
fn poseidon<'a>(inputs: impl Iterator<Item = &'a [u8]>) -> Result<[u8; 32], ProofError> {
    let mut slices: [&[u8]; FIRST_FOLD] = [&[]; FIRST_FOLD];
    let mut count = 0usize;
    for (slot, input) in slices.iter_mut().zip(inputs) {
        *slot = input;
        count = count.saturating_add(1);
    }
    let inputs = slices.get(..count).ok_or(ProofError::Hash)?;

    Ok(hashv(Parameters::Bn254X5, Endianness::BigEndian, inputs).map_err(|_| ProofError::Hash)?.to_bytes())
}

fn little_endian(big_endian: &[u8; 32]) -> [u8; 32] {
    let mut bytes = *big_endian;
    bytes.reverse();

    bytes
}

#[cfg(test)]
mod tests;
