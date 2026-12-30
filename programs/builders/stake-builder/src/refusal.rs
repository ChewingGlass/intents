//! The refusals of the builder: the preconditions that it reads before it builds.

pub use intents_builder::refusal::finish;

intents_builder::refusals! {
    pub enum Refusal {
        NoFreeSeed => ("noFreeSeed", "an account exists at every stake seed of the owner that the builder tries"),
        PoolUpdateTooLarge => (
            "poolUpdateTooLarge",
            "the stake pool's epoch update is due, and it names more stake accounts than one transaction holds",
        ),
        PoolUpdateDue => (
            "poolUpdateDue",
            "the stake pool's epoch update is due, and the plan did not run it; prepare the deposit again",
        ),
    }
}
