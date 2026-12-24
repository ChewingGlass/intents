//! The outputs of a build, in borsh. [`outputs!`](crate::outputs) declares a struct of the
//! interface's outputs. Its `FIELDS` give each field's name and wire form, and a test with the `pin`
//! feature compares them with the interface document.

use alloc::vec::Vec;

use anchor_lang::AnchorSerialize;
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

/// The wire form of a value that a build writes as one output.
pub trait OutputValue {
    const WIRE: Wire;
}

/// The outputs of an interface, in its order. [`outputs!`](crate::outputs) implements it.
pub trait Outputs: AnchorSerialize {
    const FIELDS: &'static [OutputField];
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
        #[derive(anchor_lang::AnchorSerialize)]
        $vis struct $name $(<$lifetime>)? {
            $($field_vis $field: $type),*
        }

        impl $(<$lifetime>)? $crate::Outputs for $name $(<$lifetime>)? {
            const FIELDS: &'static [$crate::OutputField] = &[
                $($crate::OutputField { name: stringify!($field), wire: <$type as $crate::OutputValue>::WIRE }),*
            ];
        }
    };
}

macro_rules! output_wire {
    ($($type:ty => $wire:ident),*) => {$(
        impl OutputValue for $type {
            const WIRE: Wire = Wire::$wire;
        }
    )*};
}

output_wire!(
    u8 => U8, u16 => U16, u32 => U32, u64 => U64, u128 => U128, bool => Bool,
    [u8; 32] => Key, Address => Key, [u8] => Bytes, str => String
);

impl<T: OutputValue + ?Sized> OutputValue for &T {
    const WIRE: Wire = T::WIRE;
}

impl<T: OutputValue> OutputValue for Vec<T> {
    const WIRE: Wire = Wire::Array { item: &T::WIRE };
}

impl<T: OutputValue> OutputValue for Option<T> {
    const WIRE: Wire = Wire::Optional { value: &T::WIRE };
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use anchor_lang::wincode::config::serialize_into;
    use anchor_lang::BORSH_CONFIG;

    use super::*;

    crate::outputs! {
        struct EveryOutput<'a> {
            small: u8,
            count: u16,
            in_range: bool,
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
    fn the_outputs_are_borsh() {
        let outputs = EveryOutput {
            small: 7,
            count: 0x0102,
            in_range: true,
            mint: Address::new_from_array([4; 32]),
            borrowed_key: &[5; 32],
            hash: &[1, 2, 3],
            name: "Al",
            amounts: vec![1, 2],
            names: vec!["a"],
            expires_at: Some(17),
            rent_cap: None,
        };
        let borsh = [
            &[7, 2, 1, 1][..],
            &[4; 32],
            &[5; 32],
            &[3, 0, 0, 0, 1, 2, 3],
            &[2, 0, 0, 0, b'A', b'l'],
            &[2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0],
            &[1, 0, 0, 0, 1, 0, 0, 0, b'a'],
            &[1, 17, 0, 0, 0, 0, 0, 0, 0, 0],
        ]
        .concat();
        let mut written = Vec::new();

        serialize_into(&mut written, &outputs, BORSH_CONFIG).unwrap();

        assert_eq!(written, borsh);
    }

    #[test]
    fn the_fields_name_each_wire_form() {
        let wire = |name: &str| EveryOutput::FIELDS.iter().find(|field| field.name == name).map(|field| field.wire);

        assert_eq!(EveryOutput::FIELDS.len(), 11);
        assert_eq!(wire("borrowed_key"), Some(Wire::Key));
        assert_eq!(wire("names"), Some(Wire::Array { item: &Wire::String }));
        assert_eq!(wire("rent_cap"), Some(Wire::Optional { value: &Wire::U64 }));
    }
}
