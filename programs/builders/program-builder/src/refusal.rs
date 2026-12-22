pub use intents_builder::refusal::finish;
use intents_builder::refusal::{refused, RefusalText};

/// A precondition of the upgrade that does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotUpgradeable,
    NotTheAuthority,
    BufferAuthority,
    NotMetadata,
}

impl intents_builder::refusal::Refusal for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::NotUpgradeable => refused(
                "notUpgradeable",
                "the program, its program data, or the buffer is not the upgradeable loader's",
            ),
            Self::NotTheAuthority => refused("notTheAuthority", "the signer is not the program's upgrade authority"),
            Self::BufferAuthority => refused("bufferAuthority", "the buffer's authority is not the signer"),
            Self::NotMetadata => refused(
                "notMetadata",
                "the metadata account is not a mutable metadata account of the program, or the buffer is not a buffer",
            ),
        }
    }
}

pub type Stop = intents_builder::refusal::Stop<Refusal>;
