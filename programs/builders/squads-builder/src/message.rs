//! A vault transaction's stored message: the counts of signers, writable signers, and writable
//! non-signers, the account keys, the instructions, and the address lookup tables.
//!
//! An instruction's account index runs over the static keys, then every writable key that the
//! tables load, in table order, then every readonly one. `vault_transaction_execute` takes the
//! loaded keys table by table instead. `ResolvedKeys` owns both orders. The builder reads each
//! table's account, which the caller passes in a `MoreAccounts` round.

use alloc::vec::Vec;

use intents_builder::account::{self, AccountData, ProgramAccount};
use intents_builder::address::from_spec;
use intents_builder::{Build, Meta};
use intents_message::{MessageKey, ResolvedKeys, TableLookup};
use intents_spec::{AccountRole, Address};
use pinocchio::account::AccountView;
use pinocchio::address::Address as ProgramAddress;

use crate::refusal::{Refusal, Stop};
use crate::squads::{Reader, SquadsSigners};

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
    pub fn read(bytes: &'d [u8]) -> Result<Self, Refusal> {
        let mut message = Reader::new(bytes);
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
    pub fn lookup_tables(&self) -> impl Iterator<Item = ProgramAddress> + '_ {
        self.lookups.iter().map(|lookup| from_spec(lookup.table))
    }

    /// Loads each table's keys from its account in `tables`, and checks that every index names a
    /// key.
    pub fn load(self, tables: &[AccountView]) -> Result<LoadedMessage<'d>, Refusal> {
        let table_data = self
            .lookup_tables()
            .map(|address| {
                let table = tables.iter().find(|table| *table.address() == address);

                table.and_then(account::data::<AddressTable>).ok_or(Refusal::BadAccount)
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
    /// Each of `messages`. The lookup tables that they load keys from take one `MoreAccounts` round.
    pub fn read_all(build: &mut Build<'_>, messages: &[&'d [u8]]) -> Result<Vec<Self>, Stop> {
        let stored = messages.iter().map(|bytes| StoredMessage::read(bytes)).collect::<Result<Vec<_>, _>>()?;
        let mut tables: Vec<_> = stored.iter().flat_map(StoredMessage::lookup_tables).collect();
        tables.sort_unstable();
        tables.dedup();
        let tables = build.require_accounts(&tables)?;

        Ok(stored.into_iter().map(|stored| stored.load(tables)).collect::<Result<_, _>>()?)
    }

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
                let mut accounts = Vec::with_capacity(instruction.accounts.len());

                for index in instruction.accounts {
                    accounts.push(key(index)?);
                }

                Ok(LoadedInstruction { program: key(&instruction.program)?.address, accounts, data: instruction.data })
            })
            .collect()
    }

    /// The accounts of `vault_transaction_execute` after its fixed ones: each table, then each key
    /// with its role, in the order that Squads checks them. Squads signs for `squads_signers` by their
    /// seeds, so no key is a signer.
    ///
    /// Squads runs the message with the signature of every key that signs the transaction, such as the
    /// executing member and the fee payer. So a message that names another signer is refused.
    pub fn execute_metas(&self, squads_signers: &SquadsSigners) -> Result<Vec<Meta>, Refusal> {
        let mut signers = self.keys.table_order().filter(|key| key.role.signer());

        if signers.any(|key| !squads_signers.contains(&key.address)) {
            return Err(Refusal::ForeignSigner);
        }

        let meta = |address: &Address, role: AccountRole| Meta::with_role(&from_spec(*address), role);
        let tables = self.tables.iter().map(|table| meta(table, AccountRole::Readonly));
        let keys = self.keys.table_order().map(|key| meta(&key.address, AccountRole::new(key.role.writable(), false)));

        let mut metas = Vec::with_capacity(self.tables.len().saturating_add(self.keys.keys().len()));
        metas.extend(tables.chain(keys));

        Ok(metas)
    }
}

/// A stored instruction with each index resolved to its key, whose role is the role in the message.
pub struct LoadedInstruction<'d> {
    pub program: Address,
    pub accounts: Vec<MessageKey>,
    pub data: &'d [u8],
}
