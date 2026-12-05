//! The refusals of the builder.

pub use sdp_intents_builder::refusal::finish;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotACoreAsset,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::NotACoreAsset => "notACoreAsset",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NotACoreAsset => "the account is not a Core asset",
        }
    }
}

pub type Stop = sdp_intents_builder::refusal::Stop<Refusal>;

#[cfg(test)]
mod tests {
    use sdp_intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let refusal = Refusal::NotACoreAsset;

        assert_eq!((refusal.code(), refusal.message()), ("notACoreAsset", "the account is not a Core asset"));
    }
}
