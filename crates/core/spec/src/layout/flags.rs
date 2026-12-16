//! `wire_flags!`: a one-byte flag set with named flags. The parser refuses a bit that no flag names.

/// Defines a `repr(transparent)` Pod flag set over a `u8`, with one constant for each flag.
macro_rules! wire_flags {
    ($(#[$meta:meta])* pub struct $name:ident { $($(#[$flag_meta:meta])* $flag:ident = $bit:literal,)+ }) => {
        $(#[$meta])*
        #[repr(transparent)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, bytemuck::Pod, bytemuck::Zeroable)]
        pub struct $name(u8);

        impl $name {
            $($(#[$flag_meta])* pub const $flag: Self = Self($bit);)+

            const KNOWN: u8 = 0 $(| $bit)+;

            pub const fn empty() -> Self {
                Self(0)
            }

            pub const fn contains(self, flags: Self) -> bool {
                self.0 & flags.0 == flags.0
            }

            /// `self` with `flags` set when `set` holds.
            pub const fn with(self, flags: Self, set: bool) -> Self {
                match set {
                    true => Self(self.0 | flags.0),
                    false => self,
                }
            }

            /// The flags, or `BadCode` when a bit names no flag.
            pub fn known(self) -> Result<Self, $crate::SpecError> {
                match self.0 & !Self::KNOWN {
                    0 => Ok(self),
                    _ => Err($crate::SpecError::BadCode),
                }
            }

            /// The flag set of `bits`, which [`Self::known`] checks.
            pub const fn from_bits(bits: u8) -> Self {
                Self(bits)
            }

            pub const fn bits(self) -> u8 {
                self.0
            }
        }

        impl core::ops::BitOr for $name {
            type Output = Self;

            fn bitor(self, other: Self) -> Self {
                Self(self.0 | other.0)
            }
        }
    };
}

pub(crate) use wire_flags;
