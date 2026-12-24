//! The outputs of a build, in borsh. [`outputs!`](crate::outputs) declares a struct of the
//! interface's outputs. Its `write` puts each field through [`OutputValue::write`], so no generic
//! serializer is linked. Its `FIELDS` give each field's name and wire form, and a test with the
//! `pin` feature compares them with the interface document.

use alloc::vec::Vec;

use pinocchio::address::Address;

/// The borsh form of an output. A key is an `address`, a `mint` or an `intent`: 32 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire {
    U8,
    U16,
    U32,
    U64,
    U128,
    Bool,
    Key,
    String,
    Bytes,
    Array { item: &'static Wire },
    Optional { value: &'static Wire },
}

#[derive(Debug)]
pub struct OutputField {
    pub name: &'static str,
    pub wire: Wire,
}

/// A value that a build writes as one output.
pub trait OutputValue {
    const WIRE: Wire;

    fn write(&self, outputs: &mut Vec<u8>);
}

/// The outputs of an interface, in its order. [`outputs!`](crate::outputs) implements it.
pub trait Outputs {
    const FIELDS: &'static [OutputField];

    fn write(&self, outputs: &mut Vec<u8>);
}

/// Declares a struct of outputs and implements [`Outputs`] for it from its fields, in order.
#[macro_export]
macro_rules! outputs {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident $(<$lifetime:lifetime>)? {
            $($field_vis:vis $field:ident: $type:ty),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis struct $name $(<$lifetime>)? {
            $($field_vis $field: $type),*
        }

        impl $(<$lifetime>)? $crate::Outputs for $name $(<$lifetime>)? {
            const FIELDS: &'static [$crate::OutputField] = &[
                $($crate::OutputField { name: stringify!($field), wire: <$type as $crate::OutputValue>::WIRE }),*
            ];

            fn write(&self, outputs: &mut $crate::__Vec<u8>) {
                $($crate::OutputValue::write(&self.$field, outputs);)*
            }
        }
    };
}

macro_rules! integer_output {
    ($($integer:ty => $wire:ident),*) => {$(
        impl OutputValue for $integer {
            const WIRE: Wire = Wire::$wire;

            fn write(&self, outputs: &mut Vec<u8>) {
                put(outputs, &self.to_le_bytes());
            }
        }
    )*};
}

integer_output!(u8 => U8, u16 => U16, u32 => U32, u64 => U64, u128 => U128);

impl OutputValue for bool {
    const WIRE: Wire = Wire::Bool;

    fn write(&self, outputs: &mut Vec<u8>) {
        put(outputs, &[u8::from(*self)]);
    }
}

impl OutputValue for [u8; 32] {
    const WIRE: Wire = Wire::Key;

    fn write(&self, outputs: &mut Vec<u8>) {
        put(outputs, self);
    }
}

impl OutputValue for Address {
    const WIRE: Wire = Wire::Key;

    fn write(&self, outputs: &mut Vec<u8>) {
        self.as_array().write(outputs)
    }
}

impl OutputValue for [u8] {
    const WIRE: Wire = Wire::Bytes;

    fn write(&self, outputs: &mut Vec<u8>) {
        write_len(self.len(), outputs);
        put(outputs, self);
    }
}

impl OutputValue for str {
    const WIRE: Wire = Wire::String;

    fn write(&self, outputs: &mut Vec<u8>) {
        self.as_bytes().write(outputs)
    }
}

impl<T: OutputValue + ?Sized> OutputValue for &T {
    const WIRE: Wire = T::WIRE;

    fn write(&self, outputs: &mut Vec<u8>) {
        (**self).write(outputs)
    }
}

impl<T: OutputValue> OutputValue for Vec<T> {
    const WIRE: Wire = Wire::Array { item: &T::WIRE };

    fn write(&self, outputs: &mut Vec<u8>) {
        write_len(self.len(), outputs);

        self.iter().for_each(|item| item.write(outputs))
    }
}

impl<T: OutputValue> OutputValue for Option<T> {
    const WIRE: Wire = Wire::Optional { value: &T::WIRE };

    fn write(&self, outputs: &mut Vec<u8>) {
        match self {
            Some(value) => {
                put(outputs, &[1]);

                value.write(outputs)
            }
            None => put(outputs, &[0]),
        }
    }
}

/// An array output with one item per row. It writes each item from its row, with no `Vec`.
pub struct Column<'r, R, T> {
    pub rows: &'r [R],
    pub item: fn(&'r R) -> T,
}

impl<R, T: OutputValue> OutputValue for Column<'_, R, T> {
    const WIRE: Wire = Wire::Array { item: &T::WIRE };

    fn write(&self, outputs: &mut Vec<u8>) {
        write_len(self.rows.len(), outputs);

        self.rows.iter().for_each(|row| (self.item)(row).write(outputs))
    }
}

/// An array output of the items of every row, in order, with no `Vec`.
pub struct Flattened<'r, R, T> {
    pub rows: &'r [R],
    pub items: fn(&'r R) -> &'r [T],
}

impl<R, T: OutputValue> OutputValue for Flattened<'_, R, T> {
    const WIRE: Wire = Wire::Array { item: &T::WIRE };

    fn write(&self, outputs: &mut Vec<u8>) {
        let len = self.rows.iter().map(|row| (self.items)(row).len()).fold(0, usize::saturating_add);
        write_len(len, outputs);

        self.rows.iter().flat_map(self.items).for_each(|item| item.write(outputs))
    }
}

/// The borsh `u32` length of a `string`, a `bytes` or an array. A length past `u32::MAX` never
/// reaches a result, because `layout::built` fails on outputs past `u16::MAX` bytes.
pub(crate) fn write_len(len: usize, outputs: &mut Vec<u8>) {
    put(outputs, &u32::try_from(len).unwrap_or(u32::MAX).to_le_bytes());
}

/// One call site for every output's bytes, so the growth of the vector is not inlined at each field.
#[inline(never)]
fn put(outputs: &mut Vec<u8>, bytes: &[u8]) {
    outputs.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use anchor_lang::wincode::config::serialize_into;
    use anchor_lang::{AnchorSerialize, BORSH_CONFIG};

    use super::*;

    crate::outputs! {
        #[derive(AnchorSerialize)]
        struct EveryOutput<'a> {
            small: u8,
            count: u16,
            index: u32,
            amount: u64,
            liquidity: u128,
            in_range: bool,
            key: [u8; 32],
            mint: Address,
            borrowed_key: &'a [u8; 32],
            hash: &'a [u8],
            name: &'a str,
            amounts: Vec<u64>,
            names: Vec<&'a str>,
            expires_at: Option<u64>,
            rent_cap: Option<u64>,
        }
    }

    #[test]
    fn the_outputs_are_the_borsh_of_the_struct() {
        let outputs = EveryOutput {
            small: 7,
            count: 0x0102,
            index: 0x0304_0506,
            amount: 0x1122_3344_5566_7788,
            liquidity: 0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10,
            in_range: true,
            key: [9; 32],
            mint: Address::new_from_array([4; 32]),
            borrowed_key: &[5; 32],
            hash: &[1, 2, 3],
            name: "Alice",
            amounts: vec![1, 2],
            names: vec!["a", "bc"],
            expires_at: Some(17),
            rent_cap: None,
        };
        let mut written = Vec::new();
        let mut borsh = Vec::new();

        Outputs::write(&outputs, &mut written);
        serialize_into(&mut borsh, &outputs, BORSH_CONFIG).unwrap();

        assert_eq!(written, borsh);
    }

    #[test]
    fn a_column_and_a_flattened_column_write_the_bytes_of_a_vec() {
        let rows: [(u64, Vec<[u8; 32]>); 3] = [(1, vec![[1; 32]]), (2, vec![]), (3, vec![[3; 32], [4; 32]])];
        let written = |value: &dyn Fn(&mut Vec<u8>)| {
            let mut bytes = Vec::new();
            value(&mut bytes);

            bytes
        };

        assert_eq!(
            written(&|bytes| Column { rows: &rows, item: |row| row.0 }.write(bytes)),
            written(&|bytes| vec![1_u64, 2, 3].write(bytes)),
        );
        assert_eq!(
            written(&|bytes| Flattened { rows: &rows, items: |row| &row.1 }.write(bytes)),
            written(&|bytes| vec![[1_u8; 32], [3; 32], [4; 32]].write(bytes)),
        );
    }

    #[test]
    fn the_fields_name_each_wire_form() {
        let wire = |name: &str| EveryOutput::FIELDS.iter().find(|field| field.name == name).map(|field| field.wire);

        assert_eq!(EveryOutput::FIELDS.len(), 15);
        assert_eq!(wire("borrowed_key"), Some(Wire::Key));
        assert_eq!(wire("names"), Some(Wire::Array { item: &Wire::String }));
        assert_eq!(wire("rent_cap"), Some(Wire::Optional { value: &Wire::U64 }));
    }
}
