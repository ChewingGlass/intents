use std::collections::BTreeSet;

use intents_spec::Address;

use crate::{read_transaction, MessageError};

/// The static account keys that a landed transaction's message can write.
pub fn landed_writes(bytes: &[u8]) -> Result<Vec<Address>, MessageError> {
    let signed = read_transaction(bytes)?;
    let message = signed.message.solana();

    Ok(message
        .static_account_keys()
        .iter()
        .enumerate()
        .filter(|(index, _)| {
            message.is_maybe_writable_with_reserved_addresses(*index, None::<&BTreeSet<solana_address::Address>>)
        })
        .map(|(_, key)| Address(key.to_bytes()))
        .collect())
}
