//! The refusals of the builder: the preconditions that it reads before it builds.

use intents_builder::refusal::common;

intents_builder::refusals! {
    /// A precondition that does not hold, as the builder returns it in `Refused`.
    pub enum Refusal {
        InvalidSquares => ("invalidSquares", "the squares are empty, repeat a square, or name a square above 24"),
        RoundClosed => ("roundClosed", "the current round takes no deploys until ORE resets the board"),
        AutomationActive => (
            "automationActive",
            "the owner has an ORE automation, which sets the amount and the squares of a deploy",
        ),
        AlreadyDeployed => (
            "alreadyDeployed",
            "the owner deployed on a square of the request in this round, and ORE skips that square",
        ),
        MaxSpendExceeded => ("maxSpendExceeded", "the deploy, its fees, and its rent cost more than maxSpend"),
        InsufficientSol => (common::INSUFFICIENT_BALANCE, "the owner holds less SOL than the deploy costs"),
        InsufficientOre => (common::INSUFFICIENT_BALANCE, "the owner holds less ORE than the amount"),
        NotAStake => ("notAStake", "the stake account is not an ORE Stake account of the owner"),
    }
}
