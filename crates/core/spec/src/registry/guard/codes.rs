//! The one-byte codes that the guard's config and counter store.

use bytemuck::{CheckedBitPattern, NoUninit};

use crate::wire::code::wire_code;

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum MintMode {
        Amount = 1,
        Percent = 2,
    }
}

wire_code! {
    /// What the guard permits of a mint that no rule names. `Refuse` permits no loss of it, and
    /// `Unlimited` does not count it.
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum Unlisted {
        Refuse = 0,
        Unlimited = 1,
    }
}

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum TokenKind {
        None = 0,
        Spl = 1,
        Token2022 = 2,
    }
}

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum CloseAuthority {
        Other = 0,
        Wallet = 1,
    }
}

wire_code! {
    /// Whether an `execute` call is open on a counter: between its two hooks.
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum CallPhase {
        Idle = 0,
        InCall = 1,
    }
}

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum DebtSlot {
        Free = 0,
        Held = 1,
    }
}

#[cfg(test)]
mod tests {
    use bytemuck::Zeroable;

    use super::*;
    use crate::wire::Checked;

    #[test]
    fn each_variant_keeps_its_stored_byte() {
        assert_eq!([MintMode::Amount.code(), MintMode::Percent.code()], [1, 2]);
        assert_eq!([Unlisted::Refuse.code(), Unlisted::Unlimited.code()], [0, 1]);
        assert_eq!([TokenKind::Spl.code(), TokenKind::Token2022.code()], [1, 2]);
        assert_eq!(CloseAuthority::Wallet.code(), 1);
        assert_eq!([CallPhase::Idle.code(), CallPhase::InCall.code()], [0, 1]);
        assert_eq!([DebtSlot::Free.code(), DebtSlot::Held.code()], [0, 1]);
    }

    #[test]
    fn a_zeroed_byte_and_an_unknown_byte_decode_as_the_list_says() {
        assert_eq!(Checked::<TokenKind, 1>::zeroed().get(), Ok(TokenKind::None));
        assert_eq!(Checked::<CloseAuthority, 1>::zeroed().get(), Ok(CloseAuthority::Other));
        assert_eq!(Checked::<Unlisted, 1>::zeroed().get(), Ok(Unlisted::Refuse));
        assert!(Checked::<MintMode, 1>::zeroed().get().is_err());
        assert!(Checked::<TokenKind, 1>::from_bytes([3]).get().is_err());
    }
}
