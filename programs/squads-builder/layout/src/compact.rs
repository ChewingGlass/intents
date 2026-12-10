//! Squads v4's compact transaction message, which a vault transaction stores: the counts of
//! signers, writable signers, and writable non-signers, then the static keys in that order, then
//! each instruction, then the address table lookups. Each list has a one-byte length, and the
//! instruction data has a two-byte length. Each key takes the union of its roles, as the message
//! form does.
//!
//! A stored message can also load keys from address lookup tables, as a v0 message does.
//! `sdp_intents_message::ResolvedKeys` owns the two orders of the loaded keys.

use alloc::vec;
use alloc::vec::Vec;

use sdp_intents_engine::MessageInstruction;
use sdp_intents_message::{MessageKey, ResolvedKeys, TableLookup};
use sdp_intents_spec::{AccountRole, Address};

/// The keys in the order that Squads requires, and the message bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SquadsMessage {
    pub keys: Vec<MessageKey>,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SquadsMessageError {
    /// A key other than the vault or an ephemeral signer is a signer. The multisig signs only for
    /// those.
    NotMultisigSigner,
    /// A count or an index of keys does not fit a byte.
    TooManyAccounts,
    TooManyInstructions,
    /// The data of an instruction does not fit a two-byte length.
    DataTooLong,
    /// A lookup table that the caller gave loads no key of the message.
    UnusedTable,
}

/// A lookup table that a message can load keys from: its address, and the addresses that it holds.
#[derive(Clone, Copy, Debug)]
pub struct LookupTable<'a> {
    pub address: Address,
    pub addresses: &'a [Address],
}

/// A compact message that loads keys from lookup tables, with the tables in its order and its keys
/// by account index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableMessage {
    pub bytes: Vec<u8>,
    pub tables: Vec<Address>,
    pub keys: ResolvedKeys,
}

/// One lookup of a message that the compiler writes.
struct WrittenLookup {
    table: Address,
    writable: Vec<u8>,
    readonly: Vec<u8>,
}

/// The keys in the order that Squads' `vault_transaction_execute` takes them: the static keys,
/// then each table's writable keys and its readonly keys.
pub fn execute_order(keys: &ResolvedKeys) -> impl Iterator<Item = MessageKey> + '_ {
    keys.table_order()
}

/// The compact message of `instructions`. Every signer must be one of `signers`: the vault and the
/// transaction's ephemeral signers.
pub fn squads_message<I: MessageInstruction>(
    instructions: &[I],
    signers: &[Address],
) -> Result<SquadsMessage, SquadsMessageError> {
    let keys = message_keys(instructions);

    if keys.iter().any(|key| key.role.signer() && !signers.contains(&key.address)) {
        return Err(SquadsMessageError::NotMultisigSigner);
    }

    let bytes = encode(&keys, &keys, instructions, &[])?;

    Ok(SquadsMessage { keys, bytes })
}

/// The compact message of `instructions`, which loads from `tables` every key that it can. A
/// signer and a program stay static, and a key that two tables hold loads from the first. Every
/// table must load a key, because a caller names each table to the stored checks.
pub fn squads_message_with_tables<I: MessageInstruction>(
    instructions: &[I],
    signers: &[Address],
    tables: &[LookupTable<'_>],
) -> Result<TableMessage, SquadsMessageError> {
    let keys = message_keys(instructions);

    if keys.iter().any(|key| key.role.signer() && !signers.contains(&key.address)) {
        return Err(SquadsMessageError::NotMultisigSigner);
    }

    let programs: Vec<Address> = instructions.iter().map(MessageInstruction::program).collect();
    let loaded_from = |key: &MessageKey| {
        if key.role.signer() || programs.contains(&key.address) {
            return None;
        }

        tables.iter().enumerate().find_map(|(table, lookup)| {
            let index = lookup.addresses.iter().position(|address| *address == key.address)?;

            Some((table, u8::try_from(index).ok()?))
        })
    };
    let statics: Vec<MessageKey> = keys.iter().filter(|key| loaded_from(key).is_none()).copied().collect();
    let in_table = |table: usize, writable: bool| -> Vec<u8> {
        let loaded = keys.iter().filter(|key| key.role.writable() == writable);

        loaded.filter_map(|key| loaded_from(key).filter(|(from, _)| *from == table).map(|(_, index)| index)).collect()
    };
    let lookups: Vec<WrittenLookup> = tables
        .iter()
        .enumerate()
        .map(|(table, lookup)| WrittenLookup {
            table: lookup.address,
            writable: in_table(table, true),
            readonly: in_table(table, false),
        })
        .collect();

    if lookups.iter().any(|lookup| lookup.writable.is_empty() && lookup.readonly.is_empty()) {
        return Err(SquadsMessageError::UnusedTable);
    }

    let views: Vec<TableLookup<'_>> = tables
        .iter()
        .zip(&lookups)
        .map(|(table, lookup)| TableLookup {
            addresses: table.addresses,
            writable: &lookup.writable,
            readonly: &lookup.readonly,
        })
        .collect();
    let resolved =
        ResolvedKeys::resolve(statics.iter().copied(), &views).map_err(|_| SquadsMessageError::TooManyAccounts)?;
    let bytes = encode(&statics, resolved.keys(), instructions, &lookups)?;

    Ok(TableMessage { bytes, tables: tables.iter().map(|table| table.address).collect(), keys: resolved })
}

/// Writable signers, readonly signers, writable non-signers, then readonly non-signers. The sort is
/// stable, so each group keeps the order in which the instructions first name its keys.
fn message_keys<I: MessageInstruction>(instructions: &[I]) -> Vec<MessageKey> {
    let named = instructions
        .iter()
        .flat_map(|instruction| accounts(instruction).chain([(instruction.program(), AccountRole::Readonly)]));
    let mut keys = named.fold(Vec::<MessageKey>::new(), |mut keys, (address, role)| {
        match keys.iter_mut().find(|key| key.address == address) {
            Some(key) => key.role = key.role.union(role),
            None => keys.push(MessageKey { address, role }),
        }

        keys
    });

    keys.sort_by_key(|key| match (key.role.signer(), key.role.writable()) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    });

    keys
}

/// `statics` are the static keys, and `indexed` every key in account index order.
fn encode<I: MessageInstruction>(
    statics: &[MessageKey],
    indexed: &[MessageKey],
    instructions: &[I],
    lookups: &[WrittenLookup],
) -> Result<Vec<u8>, SquadsMessageError> {
    let count = |predicate: fn(&MessageKey) -> bool| byte(statics.iter().filter(|key| predicate(key)).count());
    let index = |address: Address| {
        indexed.iter().position(|key| key.address == address).ok_or(SquadsMessageError::TooManyAccounts).and_then(byte)
    };

    let mut message = vec![
        count(|key| key.role.signer())?,
        count(|key| key.role.signer() && key.role.writable())?,
        count(|key| !key.role.signer() && key.role.writable())?,
        byte(statics.len())?,
    ];
    statics.iter().for_each(|key| message.extend_from_slice(&key.address.0));
    message.push(u8::try_from(instructions.len()).map_err(|_| SquadsMessageError::TooManyInstructions)?);

    for instruction in instructions {
        message.push(index(instruction.program())?);
        message.push(byte(instruction.account_count())?);

        for (address, _) in accounts(instruction) {
            message.push(index(address)?);
        }

        let data_len = u16::try_from(instruction.data().len()).map_err(|_| SquadsMessageError::DataTooLong)?;
        message.extend_from_slice(&data_len.to_le_bytes());
        message.extend_from_slice(instruction.data());
    }

    message.push(byte(lookups.len())?);

    for lookup in lookups {
        message.extend_from_slice(&lookup.table.0);
        message.push(byte(lookup.writable.len())?);
        message.extend_from_slice(&lookup.writable);
        message.push(byte(lookup.readonly.len())?);
        message.extend_from_slice(&lookup.readonly);
    }

    Ok(message)
}

fn accounts<I: MessageInstruction>(instruction: &I) -> impl Iterator<Item = (Address, AccountRole)> + '_ {
    (0..instruction.account_count()).filter_map(|index| instruction.account(index))
}

fn byte(count: usize) -> Result<u8, SquadsMessageError> {
    u8::try_from(count).map_err(|_| SquadsMessageError::TooManyAccounts)
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    struct Call {
        program: Address,
        accounts: Vec<(Address, AccountRole)>,
        data: Vec<u8>,
    }

    impl MessageInstruction for Call {
        fn program(&self) -> Address {
            self.program
        }

        fn account_count(&self) -> usize {
            self.accounts.len()
        }

        fn account(&self, index: usize) -> Option<(Address, AccountRole)> {
            self.accounts.get(index).copied()
        }

        fn data(&self) -> &[u8] {
            &self.data
        }
    }

    #[test]
    fn orders_the_keys_by_role_and_indexes_each_instruction() {
        let [vault, program, readonly, writable] = [1, 2, 3, 4].map(|byte| Address([byte; 32]));
        let call = Call {
            program,
            accounts: vec![
                (readonly, AccountRole::Readonly),
                (vault, AccountRole::WritableSigner),
                (writable, AccountRole::Writable),
            ],
            data: vec![7, 8],
        };

        let message = squads_message(&[call], &[vault]).unwrap();
        let addresses: Vec<Address> = message.keys.iter().map(|key| key.address).collect();
        let keys: Vec<u8> = addresses.iter().flat_map(|address| address.0).collect();
        let tail = [1, 3, 3, 2, 0, 1, 2, 0, 7, 8, 0];

        assert_eq!(addresses, [vault, writable, readonly, program]);
        assert_eq!(message.bytes, [&[1, 1, 1, 4][..], &keys, &tail].concat());
    }

    /// The message of `squads-builder/tests/execute.rs`, which Squads executes. A signer and a
    /// program stay static. Every writable loaded key takes an account index before any readonly one.
    #[test]
    fn loads_every_key_that_a_table_holds() {
        let [vault, to, listed, first, second] = [1, 2, 3, 4, 5].map(|byte| Address([byte; 32]));
        let system = Address([0; 32]);
        let transfer = [&2u32.to_le_bytes()[..], &7u64.to_le_bytes()].concat();
        let call = Call {
            program: system,
            accounts: vec![
                (vault, AccountRole::WritableSigner),
                (to, AccountRole::Writable),
                (listed, AccountRole::Readonly),
            ],
            data: transfer.clone(),
        };
        let tables = [
            LookupTable { address: first, addresses: &[listed, vault] },
            LookupTable { address: second, addresses: &[to, system] },
        ];

        let message = squads_message_with_tables(&[call], &[vault], &tables).unwrap();
        let data_len = u16::try_from(transfer.len()).unwrap().to_le_bytes();
        let expected = [
            &[1u8, 1, 0, 2][..],
            &vault.0,
            &system.0,
            &[1, 1, 3, 0, 2, 3],
            &data_len,
            &transfer,
            &[2],
            &first.0,
            &[0, 1, 0],
            &second.0,
            &[1, 0, 0],
        ]
        .concat();

        assert_eq!(message.bytes, expected);
        assert_eq!(message.tables, [first, second]);
        assert_eq!(message.keys.get(3).map(|key| key.address), Some(listed));
    }

    #[test]
    fn refuses_a_table_that_loads_no_key() {
        let [vault, unused] = [1, 2].map(|byte| Address([byte; 32]));
        let call = Call { program: Address([9; 32]), accounts: vec![(vault, AccountRole::Writable)], data: Vec::new() };
        let tables = [LookupTable { address: unused, addresses: &[unused] }];

        assert_eq!(squads_message_with_tables(&[call], &[vault], &tables), Err(SquadsMessageError::UnusedTable));
    }

    #[test]
    fn refuses_a_signer_other_than_the_vault() {
        let [vault, other] = [1, 2].map(|byte| Address([byte; 32]));
        let call =
            Call { program: Address([9; 32]), accounts: vec![(other, AccountRole::ReadonlySigner)], data: Vec::new() };

        assert_eq!(squads_message(&[call], &[vault]), Err(SquadsMessageError::NotMultisigSigner));
    }
}
