//! A vault transaction's stored message: the counts of signers, writable signers, and writable
//! non-signers, the account keys, the instructions, and the address lookup tables. Each instruction
//! runs with each account's role in the message, so the message form of the instructions holds those
//! roles (`intents_engine::message_form`).
//!
//! An instruction's account index runs over the static keys, then every writable key that the
//! tables load, in table order, then every readonly one. `vault_transaction_execute` takes the
//! loaded keys table by table instead. `ResolvedKeys` owns both orders. The builder reads each
//! table's account, which the caller passes in a `MoreAccounts` round.

use alloc::vec::Vec;

use intents_builder::account::{self, AccountData, ProgramAccount};
use intents_builder::Meta;
use intents_engine::{intent_output, message_form, CheckedBy, MessageInstruction};
use intents_message::{MessageKey, ResolvedKeys, TableLookup};
use intents_spec::{AccountRole, Address};
use pinocchio::account::AccountView;
use pinocchio::address::Address as ProgramAddress;

use crate::refusal::Refusal;
use crate::squads::Reader;

/// An address lookup table.
pub struct AddressTable;

impl ProgramAccount for AddressTable {
    const OWNER: ProgramAddress = ProgramAddress::from_str_const("AddressLookupTab1e1111111111111111111111111");
    const DISCRIMINATOR: &'static [u8] = &1u32.to_le_bytes();
}

/// A lookup table holds a 56-byte header before its addresses: its type, its deactivation slot, and
/// fields that a reader does not need.
const LOOKUP_TABLE_HEADER: usize = 56;
const DEACTIVATION_SLOT: core::ops::Range<usize> = 4..12;

/// One lookup of the message: the table, and the indexes in it of the keys that it loads.
struct Lookup<'d> {
    table: Address,
    writable: &'d [u8],
    readonly: &'d [u8],
}

/// The message's static keys and the counts that give each one's role.
struct StaticKeys<'d> {
    keys: &'d [u8],
    signers: usize,
    writable_signers: usize,
    writable_non_signers: usize,
}

impl StaticKeys<'_> {
    /// The writable signers come first, then the readonly signers, then the writable non-signers.
    fn role(&self, index: usize) -> AccountRole {
        let signer = index < self.signers;
        let writable = match signer {
            true => index < self.writable_signers,
            false => index.saturating_sub(self.signers) < self.writable_non_signers,
        };

        AccountRole::new(writable, signer)
    }

    fn message_keys(&self) -> impl Iterator<Item = MessageKey> + '_ {
        let (keys, _) = self.keys.as_chunks::<32>();

        keys.iter().enumerate().map(|(index, key)| MessageKey { address: Address(*key), role: self.role(index) })
    }
}

/// One stored instruction, with its accounts as indexes into the keys.
struct StoredInstruction<'d> {
    program: u8,
    accounts: &'d [u8],
    data: &'d [u8],
}

/// A stored message as it reads, before the keys of its tables are loaded.
pub struct StoredMessage<'d> {
    statics: StaticKeys<'d>,
    instructions: Vec<StoredInstruction<'d>>,
    lookups: Vec<Lookup<'d>>,
}

/// A stored message with every key that its instructions index.
pub struct LoadedMessage<'d> {
    keys: ResolvedKeys,
    tables: Vec<Address>,
    instructions: Vec<StoredInstruction<'d>>,
}

impl<'d> StoredMessage<'d> {
    pub fn read(mut message: Reader<'d>) -> Result<Self, Refusal> {
        let signers = usize::from(message.byte()?);
        let writable_signers = usize::from(message.byte()?);
        let writable_non_signers = usize::from(message.byte()?);
        let keys = message.list(32)?;
        let statics = StaticKeys { keys, signers, writable_signers, writable_non_signers };

        let count = message.u32()?;
        let instructions = (0..count)
            .map(|_| {
                Ok(StoredInstruction { program: message.byte()?, accounts: message.list(1)?, data: message.list(1)? })
            })
            .collect::<Result<Vec<_>, Refusal>>()?;

        let tables = message.u32()?;
        let lookups = (0..tables)
            .map(|_| {
                Ok(Lookup {
                    table: Address(*message.address()?),
                    writable: message.list(1)?,
                    readonly: message.list(1)?,
                })
            })
            .collect::<Result<Vec<_>, Refusal>>()?;

        Ok(Self { statics, instructions, lookups })
    }

    /// The tables that the message loads keys from, in order.
    pub fn lookup_tables(&self) -> Vec<ProgramAddress> {
        self.lookups.iter().map(|lookup| ProgramAddress::new_from_array(lookup.table.0)).collect()
    }

    /// Loads each table's keys from its account, in the order of `lookup_tables`, and checks that
    /// every index names a key.
    pub fn load(self, tables: &[AccountView]) -> Result<LoadedMessage<'d>, Refusal> {
        if tables.len() != self.lookups.len() {
            return Err(Refusal::BadAccount);
        }

        let table_data = self
            .lookups
            .iter()
            .zip(tables)
            .map(|(lookup, table)| {
                account::data::<AddressTable>(table)
                    .filter(|_| table.address().as_array() == &lookup.table.0)
                    .ok_or(Refusal::BadAccount)
            })
            .collect::<Result<Vec<_>, Refusal>>()?;
        let lookups = self
            .lookups
            .iter()
            .zip(&table_data)
            .map(|(lookup, data)| {
                let (addresses, _) = data.get(LOOKUP_TABLE_HEADER..).ok_or(Refusal::BadAccount)?.as_chunks::<32>();

                Ok(TableLookup {
                    addresses: bytemuck::cast_slice(addresses),
                    writable: lookup.writable,
                    readonly: lookup.readonly,
                })
            })
            .collect::<Result<Vec<_>, Refusal>>()?;
        let keys = ResolvedKeys::resolve(self.statics.message_keys(), &lookups).map_err(|_| Refusal::BadAccount)?;
        let tables = self.lookups.iter().map(|lookup| lookup.table).collect();

        LoadedMessage { keys, tables, instructions: self.instructions }.checked()
    }
}

/// The addresses of a table, which must be active. Its program closes a deactivated
/// table, and a stored message that loads from a closed table cannot run.
pub fn active_table_addresses<'d>(data: &'d AccountData<'_, AddressTable>) -> Result<&'d [Address], Refusal> {
    if data.get(DEACTIVATION_SLOT) != Some(&u64::MAX.to_le_bytes()[..]) {
        return Err(Refusal::BadTable);
    }

    let (addresses, rest) = data.get(LOOKUP_TABLE_HEADER..).ok_or(Refusal::BadTable)?.as_chunks::<32>();

    match rest.is_empty() {
        true => Ok(bytemuck::cast_slice(addresses)),
        false => Err(Refusal::BadTable),
    }
}

impl<'d> LoadedMessage<'d> {
    fn checked(self) -> Result<Self, Refusal> {
        let in_keys = |index: &u8| self.keys.get(*index).is_some();
        let valid = self
            .instructions
            .iter()
            .all(|instruction| in_keys(&instruction.program) && instruction.accounts.iter().all(in_keys));

        match valid {
            true => Ok(self),
            false => Err(Refusal::BadAccount),
        }
    }

    /// Each instruction with its program and accounts resolved, in order.
    pub fn instructions(&self) -> Result<Vec<LoadedInstruction<'d>>, Refusal> {
        self.instructions
            .iter()
            .map(|instruction| {
                let key = |index: &u8| self.keys.get(*index).ok_or(Refusal::BadAccount);
                let accounts = instruction.accounts.iter().map(key).collect::<Result<Vec<_>, _>>()?;

                Ok(LoadedInstruction { program: key(&instruction.program)?.address, accounts, data: instruction.data })
            })
            .collect()
    }

    /// The intent output of a message that nothing checks when it runs: every instruction with its
    /// role in the message.
    pub fn bare_output(&self) -> Result<[u8; 32], Refusal> {
        let form_hash = self.form_hash((0..self.instructions.len()).map(|position| (position, None)), None)?;

        intent_output(&form_hash, &CheckedBy::Nothing).map_err(|_| Refusal::BadCheck)
    }

    /// The intent output of the segments that `checked_by` checks. Each account holds its role in
    /// the message, so a write that the message raises shows. The vault holds the role that the
    /// checks state, because a check raises the vault to fund the intent scratch account.
    pub fn checked_output(
        &self,
        segments: &[StatedSpan],
        vault: &Address,
        checked_by: &CheckedBy<'_>,
    ) -> Result<[u8; 32], Refusal> {
        let positions = segments.iter().flat_map(|segment| {
            let mut roles = segment.roles.as_slice();

            segment.span.clone().map(move |position| {
                let count = self.instructions.get(position).map_or(0, |instruction| instruction.accounts.len());
                let (own, rest) = roles.split_at_checked(count).unwrap_or((&[], &[]));
                roles = rest;

                (position, Some(own))
            })
        });
        let form_hash = self.form_hash(positions, Some(vault))?;

        intent_output(&form_hash, checked_by).map_err(|_| Refusal::BadCheck)
    }

    fn form_hash<'r>(
        &self,
        positions: impl Iterator<Item = (usize, Option<&'r [AccountRole]>)>,
        vault: Option<&Address>,
    ) -> Result<[u8; 32], Refusal> {
        let resolved = positions
            .map(|(position, roles)| {
                let instruction = self.instructions.get(position).ok_or(Refusal::BadAccount)?;
                let program = self.keys.get(instruction.program).ok_or(Refusal::BadAccount)?.address;
                let stated = roles.is_none_or(|roles| roles.len() == instruction.accounts.len());
                let vault_role = roles.zip(vault.copied());

                match stated {
                    true => Ok(Resolved { keys: &self.keys, program, instruction, vault_role }),
                    false => Err(Refusal::BadCheck),
                }
            })
            .collect::<Result<Vec<Resolved<'_, '_, '_>>, Refusal>>()?;
        let mut bytes = Vec::new();
        message_form(&resolved, |piece| bytes.extend_from_slice(piece)).map_err(|_| Refusal::BadAccount)?;

        Ok(solana_sha256_hasher::hashv(&[&bytes]).to_bytes())
    }

    /// The accounts of `vault_transaction_execute` after its fixed ones: each table, then each key
    /// with its role, in the order that Squads checks them. The vault signs by its seeds, so no key
    /// is a signer.
    pub fn execute_metas(&self) -> Vec<Meta> {
        let meta =
            |address: &Address, writable: bool| Meta::new(&ProgramAddress::new_from_array(address.0), false, writable);
        let tables = self.tables.iter().map(|table| meta(table, false));
        let keys = squads_builder_layout::execute_order(&self.keys).map(|key| meta(&key.address, key.role.writable()));

        tables.chain(keys).collect()
    }
}

/// A stored instruction with each index resolved to its key, whose role is the role in the message.
pub struct LoadedInstruction<'d> {
    pub program: Address,
    pub accounts: Vec<MessageKey>,
    pub data: &'d [u8],
}

/// A stored instruction with the keys that resolve its indexes.
/// The instructions of one segment, and the role of each of their accounts that its check states.
pub struct StatedSpan {
    pub span: core::ops::Range<usize>,
    pub roles: Vec<AccountRole>,
}

struct Resolved<'k, 'd, 'r> {
    keys: &'k ResolvedKeys,
    program: Address,
    instruction: &'k StoredInstruction<'d>,
    /// The roles that a check states, of which only the vault's replaces its role in the message.
    vault_role: Option<(&'r [AccountRole], Address)>,
}

impl MessageInstruction for Resolved<'_, '_, '_> {
    fn program(&self) -> Address {
        self.program
    }

    fn account_count(&self) -> usize {
        self.instruction.accounts.len()
    }

    fn account(&self, index: usize) -> Option<(Address, AccountRole)> {
        let key = self.keys.get(*self.instruction.accounts.get(index)?)?;
        let role = match self.vault_role {
            Some((roles, vault)) if key.address == vault => *roles.get(index)?,
            Some(_) | None => key.role,
        };

        Some((key.address, role))
    }

    fn data(&self) -> &[u8] {
        self.instruction.data
    }
}
