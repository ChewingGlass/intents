//! An action that a refusal names for the person to run first, such as a stake pool's epoch update
//! before a deposit. The planner reads it after the refusal's message, and a wallet offers it.

use alloc::vec::Vec;

use bytemuck::bytes_of;
use intents_spec::builder::{RunFirstHeaderV1, RunFirstInputV1, RunFirstValueKind};
use pinocchio::address::Address;

use crate::BuildError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunFirstValue {
    Address(Address),
    U64(u64),
}

/// The action, by its interface id such as `solana.org/stake.liquid.update@^1`, with the inputs
/// that it takes from the refused build, run `times` times.
#[derive(Clone, Copy, Debug)]
pub struct RunFirst<'a> {
    pub interface: &'a str,
    pub inputs: &'a [(&'a str, RunFirstValue)],
    pub times: u8,
}

impl RunFirst<'_> {
    /// `RunFirstHeaderV1`, the interface, then each input.
    pub(crate) fn bytes(&self) -> Result<Vec<u8>, BuildError> {
        let len = |bytes: &str| u8::try_from(bytes.len()).map_err(|_| BuildError::TooLarge);
        let header = RunFirstHeaderV1 {
            interface_len: len(self.interface)?,
            input_count: u8::try_from(self.inputs.len()).map_err(|_| BuildError::TooLarge)?,
            times: self.times,
        };
        let mut bytes = [bytes_of(&header), self.interface.as_bytes()].concat();

        for (name, value) in self.inputs {
            let kind = match value {
                RunFirstValue::Address(_) => RunFirstValueKind::Address,
                RunFirstValue::U64(_) => RunFirstValueKind::U64,
            };
            let input = RunFirstInputV1 { name_len: len(name)?, kind: kind.into() };
            bytes.extend_from_slice(bytes_of(&input));
            bytes.extend_from_slice(name.as_bytes());

            match value {
                RunFirstValue::Address(address) => bytes.extend_from_slice(address.as_ref()),
                RunFirstValue::U64(number) => bytes.extend_from_slice(&number.to_le_bytes()),
            }
        }

        Ok(bytes)
    }
}
