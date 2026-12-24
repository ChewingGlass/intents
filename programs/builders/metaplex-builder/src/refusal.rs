//! The refusals of the builder.

pub use intents_builder::refusal::finish;

intents_builder::refusals! {
    pub enum Refusal {
        NotACoreAsset => ("notACoreAsset", "the account is not a Core asset"),
    }
}
