//! The refusals of the builder: the preconditions that it reads before it builds.

use intents_builder::refusal::common::Common;
pub use intents_builder::refusal::finish;
use intents_builder::refusal::{refused, RefusalText};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ZeroAmount,
    NoFreeSeed,
    PoolUpdateTooLarge,
}

impl intents_builder::refusal::Refusal for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.text(),
            Self::NoFreeSeed => {
                refused("noFreeSeed", "an account exists at every stake seed of the owner that the builder tries")
            }
            Self::PoolUpdateTooLarge => refused(
                "poolUpdateTooLarge",
                "the stake pool's epoch update is due, and it names more stake accounts than one transaction holds",
            ),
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
        let pinned = [
            (Refusal::ZeroAmount, "zeroAmount"),
            (Refusal::NoFreeSeed, "noFreeSeed"),
            (Refusal::PoolUpdateTooLarge, "poolUpdateTooLarge"),
        ];

        for (refusal, code) in pinned {
            assert_eq!(refusal.text().code, code);
        }
    }
}
