//! The refusals of the builder.

pub use intents_builder::refusal::finish;
use intents_builder::refusal::{refused, RefusalText};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotACoreAsset,
}

impl intents_builder::refusal::Refusal for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::NotACoreAsset => refused("notACoreAsset", "the account is not a Core asset"),
        }
    }
}

pub type Stop = intents_builder::refusal::Stop<Refusal>;

#[cfg(test)]
mod tests {
    use intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_are_pinned() {
        assert_eq!(Refusal::NotACoreAsset.text().code, "notACoreAsset");
    }
}
