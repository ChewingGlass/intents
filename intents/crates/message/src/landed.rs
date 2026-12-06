use std::collections::BTreeSet;

use sdp_intents_spec::Address;

use crate::{read_transaction, MessageError};
/// The static account keys of a landed transaction's message, and the program of each top-level
/// instruction, which `sdp_intents_planner::LandedTransaction::read` attributes events by.
/// `written` holds the static keys that the message can write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandedKeys {
    pub static_keys: Vec<Address>,
    pub programs: Vec<Address>,
    pub written: Vec<Address>,
}

impl LandedKeys {
    /// Reads a signed transaction of any version, in wire form.
    pub fn read(bytes: &[u8]) -> Result<Self, MessageError> {
        let signed = read_transaction(bytes)?;
        let message = signed.message.solana();
        let static_keys: Vec<Address> =
            message.static_account_keys().iter().map(|key| Address(key.to_bytes())).collect();
        let programs = message
            .instructions()
            .iter()
            .map(|instruction| {
                static_keys
                    .get(usize::from(instruction.program_id_index))
                    .copied()
                    .ok_or_else(|| MessageError::Decode("an instruction's program is not a static key".into()))
            })
            .collect::<Result<_, _>>()?;
        let written = (0..static_keys.len())
            .filter(|index| {
                message.is_maybe_writable_with_reserved_addresses(*index, None::<&BTreeSet<solana_address::Address>>)
            })
            .filter_map(|index| static_keys.get(index).copied())
            .collect();

        Ok(Self { static_keys, programs, written })
    }

    pub fn landed_message(&self) -> sdp_intents_planner::LandedMessage<'_> {
        sdp_intents_planner::LandedMessage { static_keys: &self.static_keys, programs: &self.programs }
    }
}
