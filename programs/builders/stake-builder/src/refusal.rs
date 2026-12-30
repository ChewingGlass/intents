//! The refusals of the builder: the preconditions that it reads before it builds.

pub use intents_builder::refusal::finish;

intents_builder::refusals! {
    pub enum Refusal {
        NoFreeSeed => ("noFreeSeed", "an account exists at every stake seed of the owner that the builder tries"),
        PoolUpdateDue => ("poolUpdateDue", "This stake pool needs its update for this epoch first."),
        PoolCurrent => ("poolCurrent", "This stake pool is already updated for this epoch."),
    }
}
