//! The action that a builder's refusal names for the person to run first, such as a stake pool's
//! epoch update before a deposit into the pool. A client offers it, and plans the refused intent
//! again after it lands.

use core::fmt;

use intents_render::base58;
use intents_spec::builder::{RunFirst, RunFirstValue};
use intents_spec::Address;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunFirstInput {
    Address(Address),
    U64(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunFirstAction {
    /// An interface id with its version range, such as `solana.org/stake.liquid.update@^1`.
    pub interface: String,
    pub inputs: Vec<(String, RunFirstInput)>,
    /// How many times the person runs it, such as once for each part of a long update.
    pub times: u8,
}

impl From<&RunFirst<'_>> for RunFirstAction {
    fn from(run_first: &RunFirst<'_>) -> Self {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let input = |value: &RunFirstValue<'_>| match value {
            RunFirstValue::Address(address) => RunFirstInput::Address(**address),
            RunFirstValue::U64(number) => RunFirstInput::U64(*number),
        };

        Self {
            interface: text(run_first.interface),
            inputs: run_first.inputs.iter().map(|one| (text(one.name), input(&one.value))).collect(),
            times: run_first.times,
        }
    }
}

/// "Run solana.org/stake.liquid.update@^1 with pool <address> first.", with the count when it is
/// more than one.
impl fmt::Display for RunFirstAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = |input: &RunFirstInput| match input {
            RunFirstInput::Address(address) => base58(address),
            RunFirstInput::U64(number) => number.to_string(),
        };
        let inputs: Vec<String> = self.inputs.iter().map(|(name, input)| format!("{name} {}", value(input))).collect();
        let with = if inputs.is_empty() { String::new() } else { format!(" with {}", inputs.join(", ")) };

        match self.times {
            0 | 1 => write!(f, "Run {}{with} first.", self.interface),
            times => write!(f, "Run {}{with} {times} times first.", self.interface),
        }
    }
}
