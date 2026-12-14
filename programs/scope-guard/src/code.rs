//! Stored codes: a one-byte field of a `Pod` account that names a variant.

/// Defines an enum and a `Pod` byte that stores it. The byte decodes with `get`, which refuses an
/// unknown code. A zeroed byte is a variant only when the list gives one the code 0.
macro_rules! stored_code {
    (pub enum $name:ident, $stored:ident { $($variant:ident = $value:literal,)+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($variant,)+
        }

        #[repr(transparent)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
        pub struct $stored(u8);

        impl $stored {
            pub const fn new(code: $name) -> Self {
                Self(match code {
                    $($name::$variant => $value,)+
                })
            }

            pub fn get(self) -> anchor_lang::Result<$name> {
                match self.0 {
                    $($value => Ok($name::$variant),)+
                    _ => Err(anchor_lang::prelude::ProgramError::InvalidAccountData),
                }
            }
        }
    };
}

stored_code! {
    pub enum MintMode, MintModeCode {
        Amount = 1,
        Percent = 2,
    }
}

stored_code! {
    pub enum TokenKind, TokenKindCode {
        None = 0,
        Spl = 1,
        Token2022 = 2,
    }
}

stored_code! {
    pub enum CloseAuthority, CloseAuthorityCode {
        Other = 0,
        Wallet = 1,
    }
}

#[cfg(test)]
mod tests {
    use bytemuck::Zeroable;

    use super::*;

    #[test]
    fn each_variant_keeps_its_stored_byte() {
        assert_eq!(bytemuck::bytes_of(&MintModeCode::new(MintMode::Amount)), [1]);
        assert_eq!(bytemuck::bytes_of(&MintModeCode::new(MintMode::Percent)), [2]);
        assert_eq!(bytemuck::bytes_of(&TokenKindCode::new(TokenKind::Spl)), [1]);
        assert_eq!(bytemuck::bytes_of(&TokenKindCode::new(TokenKind::Token2022)), [2]);
        assert_eq!(bytemuck::bytes_of(&CloseAuthorityCode::new(CloseAuthority::Wallet)), [1]);
    }

    #[test]
    fn a_zeroed_byte_and_an_unknown_byte_decode_as_the_list_says() {
        assert_eq!(TokenKindCode::zeroed().get(), Ok(TokenKind::None));
        assert_eq!(CloseAuthorityCode::zeroed().get(), Ok(CloseAuthority::Other));
        assert!(MintModeCode::zeroed().get().is_err());
        assert!(bytemuck::try_from_bytes::<TokenKindCode>(&[3]).is_ok_and(|code| code.get().is_err()));
    }
}
