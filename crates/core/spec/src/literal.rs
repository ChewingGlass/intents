use crate::Entry;
use bytemuck::{Pod, Zeroable};

use crate::layout::Checked;
use crate::{SpecError, Text, ValueType};

/// A literal value that a `ValueRef::Literal` names. `bytes` hold the value in
/// `borsh`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct LiteralV1 {
    pub value_type: Checked<ValueType, 2>,
    pub bytes: Text,
}

impl LiteralV1 {
    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        self.value_type.get()
    }
}

/// The amount that `literal` states in `bytes`: an unsigned integer, little-endian.
pub(crate) fn literal_amount(literal: &LiteralV1, bytes: &[u8]) -> Result<u128, SpecError> {
    let value_type = literal.value_type()?;
    let unsigned = value_type.base.is_unsigned() && !value_type.array;
    let len = value_type.base.integer_len().filter(|len| unsigned && *len == bytes.len()).ok_or(SpecError::BadCode)?;
    let mut wide = [0u8; 16];
    wide.get_mut(..len).ok_or(SpecError::BadCode)?.copy_from_slice(bytes);

    Ok(u128::from_le_bytes(wide))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_pinned() {
        assert_eq!(core::mem::size_of::<LiteralV1>(), 6);
    }

    #[test]
    fn an_amount_is_an_unsigned_integer_of_its_width() {
        let of = |base: crate::BaseType| LiteralV1 {
            value_type: Checked::new(ValueType { base, array: false }),
            ..LiteralV1::default()
        };

        assert_eq!(literal_amount(&of(crate::BaseType::U64), &5u64.to_le_bytes()), Ok(5));
        assert_eq!(literal_amount(&of(crate::BaseType::U128), &u128::MAX.to_le_bytes()), Ok(u128::MAX));
        assert_eq!(literal_amount(&of(crate::BaseType::U64), &5u32.to_le_bytes()), Err(SpecError::BadCode));
        assert_eq!(literal_amount(&of(crate::BaseType::I64), &5i64.to_le_bytes()), Err(SpecError::BadCode));
    }
}
