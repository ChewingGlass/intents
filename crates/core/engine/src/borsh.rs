//! Checks that bytes hold one borsh value of a value type. `Recipe::bind` checks every input once,
//! so a later read of an input never reaches past it.

use intents_spec::OutputV1;
use intents_spec::{Address, BaseType, ValueType};

/// The `u32` length before a borsh string, byte vector, or vector.
pub(crate) const LENGTH_PREFIX: usize = 4;

/// The bytes of an address, a mint, or an intent hash.
const HASH_LEN: usize = 32;

/// Whether `bytes` are exactly one value of `value_type`. An optional value starts with its tag.
pub(crate) fn is_value(value_type: ValueType, optional: bool, bytes: &[u8]) -> bool {
    // Any bytes of the right length are one integer, address or mint.
    match value_type.fixed_len() {
        Some(len) if !optional && value_type.base != BaseType::Bool => bytes.len() == len,
        _ => {
            let mut reader = BorshReader::new(bytes);

            reader.skip(value_type, optional).is_some() && reader.rest().is_empty()
        }
    }
}

/// The length of output `output`'s value at the front of `bytes`. An optional output starts with
/// its tag, and an absent one is the tag alone.
pub fn output_len(output: &OutputV1, bytes: &[u8]) -> Option<usize> {
    read_len(output.value_type().ok()?, output.optional(), bytes)
}

/// The value of an unsigned integer of type `base` in little endian, or `None` when `base` is not
/// an unsigned integer type or `bytes` are not its width.
#[inline]
pub(crate) fn unsigned(base: BaseType, bytes: &[u8]) -> Option<u128> {
    let mut reader = BorshReader::new(bytes);

    match (reader.scalar(base)?, reader.rest()) {
        (Scalar::Unsigned(value), []) => Some(value),
        _ => None,
    }
}

/// The length of the one value of `value_type` at the front of `bytes`, or `None` when they do not
/// start with one.
pub fn value_len(value_type: ValueType, bytes: &[u8]) -> Option<usize> {
    read_len(value_type, false, bytes)
}

fn read_len(value_type: ValueType, optional: bool, bytes: &[u8]) -> Option<usize> {
    let mut reader = BorshReader::new(bytes);
    reader.skip(value_type, optional)?;

    bytes.len().checked_sub(reader.rest().len())
}

/// One value of a base type, as borsh holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scalar<'v> {
    Bool(bool),
    Address(&'v Address),
    Text(&'v str),
    /// The bytes of a byte vector or of a stated intent, or the 32 bytes of an intent hash.
    Bytes(&'v [u8]),
    Unsigned(u128),
    Signed(i128),
}

/// Reads borsh values from the front of some bytes. It is the one reader of inputs and outputs, so
/// each reader refuses the same bytes: an option tag or a bool byte other than 0 or 1, a string
/// that is not UTF-8, and a value that the bytes cut short.
#[derive(Clone, Copy, Debug)]
pub struct BorshReader<'v>(&'v [u8]);

impl<'v> BorshReader<'v> {
    pub fn new(bytes: &'v [u8]) -> Self {
        Self(bytes)
    }

    /// The bytes after the values read so far.
    pub fn rest(&self) -> &'v [u8] {
        self.0
    }

    /// Whether an optional value is present.
    #[inline]
    pub fn tag(&mut self) -> Option<bool> {
        match self.take(1)? {
            [0] => Some(false),
            [1] => Some(true),
            _ => None,
        }
    }

    /// The `u32` length of a string, byte vector, or vector.
    pub fn length(&mut self) -> Option<usize> {
        let [a, b, c, d] = *self.take(LENGTH_PREFIX)?.first_chunk::<LENGTH_PREFIX>()?;

        usize::try_from(u32::from_le_bytes([a, b, c, d])).ok()
    }

    #[inline]
    pub fn scalar(&mut self, base: BaseType) -> Option<Scalar<'v>> {
        let scalar = match base {
            BaseType::Bool => Scalar::Bool(self.tag()?),
            BaseType::Address | BaseType::Mint => Scalar::Address(bytemuck::try_from_bytes(self.take(HASH_LEN)?).ok()?),
            BaseType::Intent => Scalar::Bytes(self.take(HASH_LEN)?),
            BaseType::String => {
                let len = self.length()?;

                Scalar::Text(core::str::from_utf8(self.take(len)?).ok()?)
            }
            BaseType::Bytes | BaseType::StatedIntent => {
                let len = self.length()?;

                Scalar::Bytes(self.take(len)?)
            }
            BaseType::U8 | BaseType::U16 | BaseType::U32 | BaseType::U64 | BaseType::U128 => {
                Scalar::Unsigned(u128::from_le_bytes(widened(self.take(base.integer_len()?)?, 0)?))
            }
            BaseType::I8 | BaseType::I16 | BaseType::I32 | BaseType::I64 | BaseType::I128 => {
                let bytes = self.take(base.integer_len()?)?;
                let fill = if bytes.last().is_some_and(|top| top & 0x80 != 0) { 0xff } else { 0 };

                Scalar::Signed(i128::from_le_bytes(widened(bytes, fill)?))
            }
        };

        Some(scalar)
    }

    /// Reads one value of `value_type` and keeps nothing of it.
    fn skip(&mut self, value_type: ValueType, optional: bool) -> Option<()> {
        if optional && !self.tag()? {
            return Some(());
        }

        if !value_type.array {
            return self.scalar(value_type.base).map(drop);
        }

        // Each element takes at least one byte, so the loop ends when the bytes do.
        (0..self.length()?).try_for_each(|_| self.scalar(value_type.base).map(drop))
    }

    fn take(&mut self, len: usize) -> Option<&'v [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;

        Some(taken)
    }
}

/// `bytes` in the low end of 16 bytes, with `fill` above them.
fn widened(bytes: &[u8], fill: u8) -> Option<[u8; 16]> {
    let mut wide = [fill; 16];
    wide.get_mut(..bytes.len())?.copy_from_slice(bytes);

    Some(wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(base: BaseType) -> ValueType {
        ValueType { base, array: false }
    }

    #[test]
    fn an_optional_output_starts_with_its_tag() {
        let output =
            |optional| OutputV1::new(Default::default(), of(BaseType::U64), optional, intents_spec::Display::PLAIN);

        assert_eq!(output_len(&output(true), &[0, 9]), Some(1));
        assert_eq!(output_len(&output(true), &[1, 0, 0, 0, 0, 0, 0, 0, 0, 9]), Some(9));
        assert_eq!(output_len(&output(true), &[2]), None);
        assert_eq!(output_len(&output(false), &[0; 9]), Some(8));
    }

    #[test]
    fn accepts_exactly_one_value() {
        assert!(is_value(of(BaseType::U64), false, &[0; 8]));
        assert!(!is_value(of(BaseType::U64), false, &[0; 9]));
        assert!(is_value(of(BaseType::String), true, &[0]));
        assert!(is_value(of(BaseType::String), true, &[1, 2, 0, 0, 0, b'h', b'i']));
        assert!(!is_value(of(BaseType::String), true, &[1, 2, 0, 0, 0, 0xff, 0xfe]));
        assert!(!is_value(of(BaseType::Bool), false, &[2]));
        assert!(is_value(ValueType { base: BaseType::U16, array: true }, false, &[2, 0, 0, 0, 1, 0, 2, 0]));
        assert!(!is_value(ValueType { base: BaseType::U16, array: true }, false, &[9, 0, 0, 0, 1, 0]));
    }

    /// The length check of a fixed-size type accepts the same bytes as the reader.
    #[test]
    fn a_fixed_size_value_is_its_length() {
        let bases = [BaseType::U8, BaseType::I16, BaseType::U64, BaseType::I128, BaseType::Address, BaseType::Mint];

        for base in bases {
            for len in 0..40 {
                let bytes = vec![0xff; len];
                let mut reader = BorshReader::new(&bytes);
                let read = reader.skip(of(base), false).is_some() && reader.rest().is_empty();

                assert_eq!(is_value(of(base), false, &bytes), read, "{base:?} of {len} bytes");
            }
        }
    }
}
