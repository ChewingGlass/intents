//! The keys of a message by account index, including the keys that it loads from address lookup
//! tables. [`ResolvedKeys`] is the one owner of the two orders of loaded keys. The account index
//! order of a v0 message, and of a Squads vault transaction's stored message, is the static keys,
//! then every table's writable keys, then every table's readonly keys. [`ResolvedKeys::table_order`]
//! gives the keys table by table instead, which Squads' `vault_transaction_execute` takes.
//!
//! This part has no Solana dependency and allocates only with `alloc`, so a program reads loaded
//! keys through it too.

use alloc::vec::Vec;

use intents_spec::{AccountRole, Address};

/// A key of the message. A program is a readonly key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageKey {
    pub address: Address,
    pub role: AccountRole,
}

/// One address table lookup of a message: the table's addresses, and the indexes of the keys that
/// it loads writable and readonly.
#[derive(Clone, Copy, Debug)]
pub struct TableLookup<'a> {
    pub addresses: &'a [Address],
    pub writable: &'a [u8],
    pub readonly: &'a [u8],
}

/// A lookup names an index past the end of its table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingTableKey {
    pub lookup: usize,
    pub index: u8,
}

/// The keys of a message by account index, and how many keys each table loads. A loaded key is
/// never a signer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedKeys {
    keys: Vec<MessageKey>,
    statics: usize,
    loaded: Vec<LoadedCounts>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LoadedCounts {
    writable: usize,
    readonly: usize,
}

impl ResolvedKeys {
    pub fn resolve(
        statics: impl IntoIterator<Item = MessageKey>,
        lookups: &[TableLookup<'_>],
    ) -> Result<Self, MissingTableKey> {
        let statics = statics.into_iter();
        let loaded_count = lookups.iter().map(|lookup| lookup.writable.len().saturating_add(lookup.readonly.len()));
        let mut keys = Vec::with_capacity(statics.size_hint().0.saturating_add(loaded_count.sum()));
        keys.extend(statics);
        let static_count = keys.len();

        for key in loaded(lookups, AccountRole::Writable, |lookup| lookup.writable).chain(loaded(
            lookups,
            AccountRole::Readonly,
            |lookup| lookup.readonly,
        )) {
            keys.push(key?);
        }

        let loaded = lookups
            .iter()
            .map(|lookup| LoadedCounts { writable: lookup.writable.len(), readonly: lookup.readonly.len() })
            .collect();

        Ok(Self { keys, statics: static_count, loaded })
    }

    /// The static keys, then each table's writable keys and its readonly keys, table by table.
    pub fn table_order(&self) -> impl Iterator<Item = MessageKey> + '_ {
        let writable_total = self.loaded.iter().fold(0, |total: usize, counts| total.saturating_add(counts.writable));
        let start = (self.statics, self.statics.saturating_add(writable_total));
        let tables = self.loaded.iter().scan(start, |(writable_at, readonly_at), counts| {
            let writable = *writable_at..writable_at.saturating_add(counts.writable);
            let readonly = *readonly_at..readonly_at.saturating_add(counts.readonly);
            *writable_at = writable.end;
            *readonly_at = readonly.end;

            Some(writable.chain(readonly))
        });

        (0..self.statics).chain(tables.flatten()).filter_map(|index| self.keys.get(index).copied())
    }

    /// The key at account index `index`.
    pub fn get(&self, index: u8) -> Option<MessageKey> {
        self.keys.get(usize::from(index)).copied()
    }

    /// Every key, in account index order.
    pub fn keys(&self) -> &[MessageKey] {
        &self.keys
    }
}

fn loaded<'l>(
    lookups: &'l [TableLookup<'l>],
    role: AccountRole,
    indexes: fn(&TableLookup<'l>) -> &'l [u8],
) -> impl Iterator<Item = Result<MessageKey, MissingTableKey>> + 'l {
    lookups.iter().enumerate().flat_map(move |(lookup_index, lookup)| {
        indexes(lookup).iter().map(move |index| {
            let address = lookup.addresses.get(usize::from(*index)).copied();

            address
                .map(|address| MessageKey { address, role })
                .ok_or(MissingTableKey { lookup: lookup_index, index: *index })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In account index order every table's writable keys come before any table's readonly key. A
    /// Squads execution takes them table by table.
    #[test]
    fn resolves_loaded_keys_in_index_order_and_in_table_order() {
        let [vault, first_readonly, second_writable, missing] = [1, 2, 3, 4].map(|byte| Address([byte; 32]));
        let vault_key = MessageKey { address: vault, role: AccountRole::WritableSigner };
        let first = [first_readonly];
        let second = [second_writable];
        let lookups = [
            TableLookup { addresses: &first, writable: &[], readonly: &[0] },
            TableLookup { addresses: &second, writable: &[0], readonly: &[] },
        ];

        let resolved = ResolvedKeys::resolve([vault_key], &lookups).unwrap();

        assert_eq!(
            resolved.keys(),
            [
                vault_key,
                MessageKey { address: second_writable, role: AccountRole::Writable },
                MessageKey { address: first_readonly, role: AccountRole::Readonly },
            ]
        );
        assert_eq!(resolved.get(1).map(|key| key.address), Some(second_writable));

        let table_order: Vec<Address> = resolved.table_order().map(|key| key.address).collect();
        assert_eq!(table_order, [vault, first_readonly, second_writable]);

        let past_end = [TableLookup { addresses: &[missing], writable: &[1], readonly: &[] }];
        assert_eq!(ResolvedKeys::resolve([vault_key], &past_end), Err(MissingTableKey { lookup: 0, index: 1 }));
    }
}
