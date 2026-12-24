//! The funder slots and the account kinds that an implementation declares, with each program
//! resolved. A program that names an account needs [`Recipe::resolve`] first.

use intents_spec::{AccountKindV1, AuthorityV1, FunderSlotV1};
use intents_spec::{Address, Implementation, ValueRef, KEY_BYTES};

use crate::payers::FunderSlot;
use crate::{EngineError, Recipe};

/// A kind of account whose authority fields rule 3 keeps: the accounts that `owner` owns, whose
/// data starts with `discriminator`, and is `data_len` bytes long when `data_len` is not zero.
#[derive(Clone, Copy)]
pub struct DeclaredKind<'a> {
    pub name: &'a [u8],
    pub owner: Address,
    pub discriminator: &'a [u8],
    pub data_len: u16,
    authorities: &'a [AuthorityV1],
    literal_owner: bool,
    implementation: Implementation<'a>,
}

/// A 32-byte key at `offset`, set only when `tag` precedes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredAuthority<'a> {
    pub offset: u16,
    pub tag: &'a [u8],
}

impl DeclaredAuthority<'_> {
    /// The bytes that stay when the key stays: the tag, then the key.
    pub fn bytes(&self) -> core::ops::Range<u16> {
        let tag_len = u16::try_from(self.tag.len()).unwrap_or(u16::MAX);

        self.offset.saturating_sub(tag_len)..self.offset.saturating_add(KEY_BYTES)
    }
}

impl<'a> DeclaredKind<'a> {
    pub fn matches(&self, owner: &Address, data: &[u8]) -> bool {
        let length_fits = self.data_len == 0 || usize::from(self.data_len) == data.len();

        self.owner == *owner && length_fits && data.starts_with(self.discriminator)
    }

    pub fn covers_remote_layout(&self) -> bool {
        self.literal_owner && (self.data_len > 0 || !self.discriminator.is_empty())
    }

    pub fn authorities(&self) -> impl Iterator<Item = Result<DeclaredAuthority<'a>, EngineError>> + 'a {
        let implementation = self.implementation;

        self.authorities.iter().map(move |authority| {
            Ok(DeclaredAuthority { offset: authority.offset.get(), tag: implementation.text(authority.tag)? })
        })
    }
}

impl<'a> Recipe<'a> {
    /// Each funder slot that the implementation declares. A table that does not decode yields its
    /// error.
    pub fn funder_slots(&self) -> impl Iterator<Item = Result<FunderSlot<'a>, EngineError>> + '_ {
        let implementation = *self.implementation();
        let slots: Result<&'a [FunderSlotV1], _> = implementation.funder_slots();
        let table_error = slots.err().map(|error| Err(error.into()));

        slots
            .unwrap_or_default()
            .iter()
            .map(move |slot| {
                Ok(FunderSlot {
                    program: self.declared_program(slot.program)?,
                    data_prefix: implementation.text(slot.data_prefix)?,
                    account: slot.account,
                    prefund_lamports: slot.prefund_lamports.get(),
                })
            })
            .chain(table_error)
    }

    /// Each account kind that the implementation declares. A table that does not decode yields its
    /// error, so no caller reads it as a table with no kind.
    pub fn account_kinds(&self) -> impl Iterator<Item = Result<DeclaredKind<'a>, EngineError>> + '_ {
        let implementation = *self.implementation();
        let kinds: Result<&'a [AccountKindV1], _> = implementation.account_kinds();
        let table_error = kinds.err().map(|error| Err(error.into()));

        kinds
            .unwrap_or_default()
            .iter()
            .map(move |kind| {
                Ok(DeclaredKind {
                    name: implementation.text(kind.name)?,
                    owner: self.declared_program(kind.owner)?,
                    discriminator: implementation.text(kind.discriminator)?,
                    data_len: kind.data_len.get(),
                    authorities: implementation.kind_authorities(kind)?,
                    literal_owner: matches!(kind.owner.get()?, ValueRef::ImplementationAddress(_)),
                    implementation,
                })
            })
            .chain(table_error)
    }

    fn declared_program(&self, program: intents_spec::wire::Checked<ValueRef, 2>) -> Result<Address, EngineError> {
        Ok(*self.address_context().address(program.get()?)?)
    }
}
