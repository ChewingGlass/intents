use bytemuck::{CheckedBitPattern, NoUninit};

use crate::wire::code::wire_code;
use crate::Encoding;

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum BaseType {
        U8 = 1,
        U16 = 2,
        U32 = 3,
        U64 = 4,
        U128 = 5,
        I8 = 6,
        I16 = 7,
        I32 = 8,
        I64 = 9,
        I128 = 10,
        Bool = 11,
        Address = 12,
        Mint = 13,
        String = 14,
        Bytes = 15,
        /// Another intent that the recipe's accounts hold, such as a multisig's transaction. Only
        /// an output has this type. Its value is `intents_engine::intent_output` of the stored
        /// transaction, and the registry checks the step's nested call against it.
        Intent = 16,
        /// An intent that the signer states, such as a multisig proposal's transaction. Only an
        /// input has this type, and an interface has at most one. Its value is the intent's
        /// document as a borsh `Vec<u8>`. JSON calls it `intent`, as it calls an intent output.
        StatedIntent = 17,
    }
}

impl BaseType {
    pub fn is_unsigned(self) -> bool {
        matches!(self, Self::U8 | Self::U16 | Self::U32 | Self::U64 | Self::U128)
    }

    /// An address or a mint.
    pub fn is_key(self) -> bool {
        matches!(self, Self::Address | Self::Mint)
    }

    pub fn is_signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::I128)
    }

    /// The bytes of one value of an integer type, or `None` for another type.
    pub fn integer_len(self) -> Option<usize> {
        match self {
            Self::U8 | Self::I8 => Some(1),
            Self::U16 | Self::I16 => Some(2),
            Self::U32 | Self::I32 => Some(4),
            Self::U64 | Self::I64 => Some(8),
            Self::U128 | Self::I128 => Some(16),
            Self::Bool
            | Self::Address
            | Self::Mint
            | Self::String
            | Self::Bytes
            | Self::Intent
            | Self::StatedIntent => None,
        }
    }

    /// The little-endian encoding of an integer type at its own width, or `None` for another type.
    #[cfg(not(target_os = "solana"))]
    pub fn integer_encoding(self) -> Option<Encoding> {
        INTEGER_ENCODINGS.into_iter().find(|(base, _)| *base == self).map(|(_, encoding)| encoding)
    }
}

impl Encoding {
    /// The integer type that this encoding writes at its own width, or `None` for another encoding.
    #[inline]
    pub fn integer_type(self) -> Option<BaseType> {
        INTEGER_ENCODINGS.into_iter().find(|(_, encoding)| *encoding == self).map(|(base, _)| base)
    }
}

const INTEGER_ENCODINGS: [(BaseType, Encoding); 10] = [
    (BaseType::U8, Encoding::U8),
    (BaseType::U16, Encoding::U16Le),
    (BaseType::U32, Encoding::U32Le),
    (BaseType::U64, Encoding::U64Le),
    (BaseType::U128, Encoding::U128Le),
    (BaseType::I8, Encoding::I8),
    (BaseType::I16, Encoding::I16Le),
    (BaseType::I32, Encoding::I32Le),
    (BaseType::I64, Encoding::I64Le),
    (BaseType::I128, Encoding::I128Le),
];

impl ValueType {
    /// One unsigned integer or one key, which a compute node's value fits.
    pub fn is_unsigned_or_key(self) -> bool {
        !self.array && (self.base.is_unsigned() || self.base.is_key())
    }

    /// A type that an optional output can have: one number, bool or string, which a message prints
    /// in an optional segment.
    pub fn can_be_absent(self) -> bool {
        let printable =
            self.base.is_unsigned() || self.base.is_signed() || matches!(self.base, BaseType::Bool | BaseType::String);

        printable && !self.array
    }

    /// The bytes of one value of a scalar type that always has the same size: an integer, a bool,
    /// an address, or a mint. `None` for any other type.
    pub fn fixed_len(self) -> Option<usize> {
        if self.array {
            return None;
        }

        match self.base {
            BaseType::Bool => Some(1),
            BaseType::Address | BaseType::Mint => Some(32),
            BaseType::String | BaseType::Bytes | BaseType::Intent | BaseType::StatedIntent => None,
            integer @ BaseType::U8
            | integer @ BaseType::U16
            | integer @ BaseType::U32
            | integer @ BaseType::U64
            | integer @ BaseType::U128
            | integer @ BaseType::I8
            | integer @ BaseType::I16
            | integer @ BaseType::I32
            | integer @ BaseType::I64
            | integer @ BaseType::I128 => integer.integer_len(),
        }
    }
}

/// The type of an input, an output, or a literal. Version 1 has scalar types and arrays of them.
/// An entry stores it as `Checked<ValueType, 2>`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CheckedBitPattern, NoUninit)]
pub struct ValueType {
    pub base: BaseType,
    pub array: bool,
}

const _: () = assert!(core::mem::size_of::<ValueType>() == 2);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_form_is_the_base_then_the_array_byte() {
        let array = ValueType { base: BaseType::U64, array: true };

        assert_eq!(bytemuck::bytes_of(&array), [4, 1]);
        assert_eq!(bytemuck::checked::try_from_bytes::<ValueType>(&[4, 1]), Ok(&array));
        assert!(bytemuck::checked::try_from_bytes::<ValueType>(&[4, 2]).is_err());
        assert!(bytemuck::checked::try_from_bytes::<ValueType>(&[0, 0]).is_err());
    }
}
