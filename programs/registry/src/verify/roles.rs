//! The instructions sysvar holds each account's role in the whole transaction, not its role in one
//! instruction. An account is writable or a signer in every instruction when one instruction, or
//! the fee payer slot, makes it so. So a role that another instruction raises is a role that the
//! span holds too.
//!
//! A raised write lets the span change the account, so the account is guarded as if the span named
//! it writable. A raised signature lets the span use a key's authority that its stated roles never
//! show, and that no postcondition of this intent bounds, so it fails. Only [`CheckedRoles::check`]
//! builds the roles that the guards bound, so no guarded set comes from roles that the sysvar
//! did not confirm.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_guards::Meta;
use sdp_intents_spec::{AccountRole, Address};

use crate::error::RegistryError;
use crate::verify::position::BuiltSpan;
use crate::verify::span::SpanPayers;

/// Each account of a built span with the role that the span holds: its stated role, made writable
/// when the sysvar shows a write that another instruction raised.
pub struct CheckedRoles {
    named: Vec<Meta>,
}

impl CheckedRoles {
    /// Fails unless the sysvar gives each account of `built` the signer flag of the union of its
    /// roles in `stated` and, for the fee payer, a writable signer, and a write at least where the
    /// union has one. Each guarded payer sits only in a funder slot ([`SpanPayers::check_slots`]).
    pub fn check(built: &BuiltSpan, payers: &SpanPayers<'_>, stated: Vec<Meta>) -> Result<Self> {
        payers.check_slots(built.instructions())?;

        let roles = TransactionRoles::of(&payers.fee, &stated);
        let mut raised_writes: Vec<Address> = Vec::new();

        for meta in built.instructions().iter().flat_map(|instruction| &instruction.accounts) {
            let expected = roles.role(&meta.address);
            require!(expected.signer() == meta.role.signer(), RegistryError::WrongRole);
            require!(meta.role.writable() || !expected.writable(), RegistryError::WrongRole);

            if meta.role.writable() && !expected.writable() && !raised_writes.contains(&meta.address) {
                raised_writes.push(meta.address);
            }
        }

        let raise = |meta: Meta| match raised_writes.contains(&meta.address) {
            true => Meta { address: meta.address, role: meta.role.union(AccountRole::Writable) },
            false => meta,
        };

        Ok(Self { named: stated.into_iter().map(raise).collect() })
    }

    pub fn named(&self) -> &[Meta] {
        &self.named
    }
}

struct TransactionRoles {
    entries: Vec<RoleEntry>,
}

struct RoleEntry {
    address: Address,
    role: AccountRole,
}

impl TransactionRoles {
    fn of(fee_payer: &Address, named: &[Meta]) -> Self {
        let fee_payer = RoleEntry { address: *fee_payer, role: AccountRole::WritableSigner };

        named.iter().fold(Self { entries: alloc::vec![fee_payer] }, |mut roles, meta| {
            roles.add(&meta.address, meta.role);
            roles
        })
    }

    fn add(&mut self, address: &Address, role: AccountRole) {
        match self.entries.iter_mut().find(|entry| entry.address == *address) {
            Some(entry) => entry.role = entry.role.union(role),
            None => self.entries.push(RoleEntry { address: *address, role }),
        }
    }

    /// The role that the sysvar must show for `address`.
    fn role(&self, address: &Address) -> AccountRole {
        self.entries.iter().find(|entry| entry.address == *address).map_or(AccountRole::Readonly, |entry| entry.role)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_is_the_union_of_the_instructions_and_the_fee_payer() {
        let fee_payer = Address([1; 32]);
        let account = Address([2; 32]);
        let named = [
            Meta { address: account, role: AccountRole::ReadonlySigner },
            Meta { address: account, role: AccountRole::Writable },
            Meta { address: fee_payer, role: AccountRole::Readonly },
        ];
        let roles = TransactionRoles::of(&fee_payer, &named);

        assert_eq!(roles.role(&account), AccountRole::WritableSigner);
        assert_eq!(roles.role(&fee_payer), AccountRole::WritableSigner);
        assert_eq!(roles.role(&Address([3; 32])), AccountRole::Readonly);
    }
}
