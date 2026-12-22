//! The funder slots, the account kinds and the stored message that an implementation declares,
//! with each program resolved. A program that names an account needs [`Recipe::resolve`] first.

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

/// Which instructions store the stated intent's message. `offset` is where the `u32` length of the
/// message starts in the instruction data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredStoredMessage<'a> {
    pub program: Address,
    pub data_prefix: &'a [u8],
    pub offset: usize,
}

impl<'a> Recipe<'a> {
    /// The stored message that the implementation declares.
    pub fn stored_message(&self) -> Result<Option<DeclaredStoredMessage<'a>>, EngineError> {
        let Some(declared) = self.implementation().stored_message()? else {
            return Ok(None);
        };

        Ok(Some(DeclaredStoredMessage {
            program: *self.address_context().address(declared.program)?,
            data_prefix: declared.data_prefix,
            offset: declared.offset,
        }))
    }

    /// Each funder slot that the implementation declares.
    pub fn funder_slots(&self) -> impl Iterator<Item = Result<FunderSlot<'a>, EngineError>> + '_ {
        let implementation = *self.implementation();
        let slots: &'a [FunderSlotV1] = implementation.funder_slots().unwrap_or_default();

        slots.iter().map(move |slot| {
            Ok(FunderSlot {
                program: self.declared_program(slot.program)?,
                data_prefix: implementation.text(slot.data_prefix)?,
                account: slot.account,
                prefund_lamports: slot.prefund_lamports.get(),
            })
        })
    }

    /// Each account kind that the implementation declares.
    pub fn account_kinds(&self) -> impl Iterator<Item = Result<DeclaredKind<'a>, EngineError>> + '_ {
        let implementation = *self.implementation();
        let kinds: &'a [AccountKindV1] = implementation.account_kinds().unwrap_or_default();

        kinds.iter().map(move |kind| {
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
    }

    fn declared_program(&self, program: intents_spec::wire::Checked<ValueRef, 2>) -> Result<Address, EngineError> {
        Ok(*self.address_context().address(program.get()?)?)
    }
}
