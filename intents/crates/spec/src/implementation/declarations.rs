//! What an implementation declares about the programs that its span calls (`DESIGN.md`, 4.5).
//! Spec 1.9 adds it. Its fixed part follows the `applies` messages' fixed part in the extension area.
//!
//! A funder slot names an account of an instruction where a payer may stand, because the instruction
//! creates an account and takes its rent from that account. The System and associated token account
//! creates need no declaration. An account kind names the accounts of one program whose authority
//! fields rule 3 keeps, as it keeps a mint's.
//!
//! The registry and the planner read both from the approved implementation that they verify. The
//! rent cap still bounds what a payer spends in any slot.

use bytemuck::{Pod, Zeroable};

use super::applies_messages::AppliesMessagesDocV1;
use super::build::BuildDocV1;
use super::compute::ComputeDocV1;
use super::landed::LandedDocV1;
use super::names::NamesDocV1;
use super::read_bindings::ReadBindingsDocV1;
use super::view::Implementation;
use super::wire::RecipeKind;
use crate::counts::Counts;
use crate::region::Region;
use crate::{
    PodU16, PodU64, PoolRefV1, RangeV1, SpecError, TableRefV1, ValueRef, ValueRefV1, ValueSource, DECLARATIONS_MINOR,
};

/// The most bytes of a data prefix and of a discriminator.
pub const MAX_MATCH_BYTES: usize = 8;
/// The most bytes of the tag that marks a key as set, such as a `COption`'s 4 bytes.
pub const MAX_TAG_BYTES: usize = 4;
/// The most bytes of an account kind's name.
pub const MAX_KIND_NAME_BYTES: usize = 32;
pub const KEY_BYTES: u16 = 32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct DeclarationsDocV1 {
    pub funder_slots: TableRefV1,
    pub account_kinds: TableRefV1,
    pub authorities: TableRefV1,
}

/// A payer may stand at account `account` of an instruction of `program` whose data starts with
/// `data_prefix`. `program` is an address or an account. The accounts that the instruction funds
/// may hold at most `prefund_lamports` together above their rent-exempt minimums.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct FunderSlotV1 {
    pub program: ValueRefV1,
    pub account: u8,
    pub data_prefix: PoolRefV1,
    pub prefund_lamports: PodU64,
}

/// The accounts that `owner` owns whose data starts with `discriminator`, and is `data_len` bytes
/// long when `data_len` is not zero. `authorities` is a range of the authorities table. `name` is
/// what a guarantee calls the kind, such as `Kamino obligation`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AccountKindV1 {
    pub name: PoolRefV1,
    pub owner: ValueRefV1,
    pub discriminator: PoolRefV1,
    pub data_len: PodU16,
    pub authorities: RangeV1,
}

/// A 32-byte key at `offset`. A `tag` that is not empty sits just before the key, and the key is
/// set only when the tag is there, as with a `COption`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AuthorityV1 {
    pub offset: PodU16,
    pub tag: PoolRefV1,
}

const _: () = assert!(core::mem::size_of::<DeclarationsDocV1>() == 9);
const _: () = assert!(core::mem::size_of::<FunderSlotV1>() == 15);
const _: () = assert!(core::mem::offset_of!(FunderSlotV1, account) == 2);
const _: () = assert!(core::mem::offset_of!(FunderSlotV1, data_prefix) == 3);
const _: () = assert!(core::mem::offset_of!(FunderSlotV1, prefund_lamports) == 7);
const _: () = assert!(core::mem::size_of::<AccountKindV1>() == 14);
const _: () = assert!(core::mem::offset_of!(AccountKindV1, owner) == 4);
const _: () = assert!(core::mem::offset_of!(AccountKindV1, discriminator) == 6);
const _: () = assert!(core::mem::offset_of!(AccountKindV1, data_len) == 10);
const _: () = assert!(core::mem::offset_of!(AccountKindV1, authorities) == 12);
const _: () = assert!(core::mem::size_of::<AuthorityV1>() == 6);
const _: () = assert!(core::mem::offset_of!(AuthorityV1, tag) == 2);
const _: () = assert!(core::mem::align_of::<DeclarationsDocV1>() == 1);
const _: () = assert!(core::mem::align_of::<AccountKindV1>() == 1);

impl<'a> Implementation<'a> {
    /// The declarations' fixed part, or none before spec 1.9.
    pub fn declarations_doc(&self) -> Result<Option<&'a DeclarationsDocV1>, SpecError> {
        if self.spec_minor() < DECLARATIONS_MINOR {
            return Ok(None);
        }

        let offset = self
            .recipe_extension_len()?
            .saturating_add(core::mem::size_of::<NamesDocV1>())
            .saturating_add(core::mem::size_of::<LandedDocV1>())
            .saturating_add(core::mem::size_of::<BuildDocV1>())
            .saturating_add(core::mem::size_of::<ComputeDocV1>())
            .saturating_add(core::mem::size_of::<ReadBindingsDocV1>())
            .saturating_add(core::mem::size_of::<AppliesMessagesDocV1>());

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    pub fn funder_slots(&self) -> Result<&'a [FunderSlotV1], SpecError> {
        match self.declarations_doc()? {
            Some(doc) => self.table(doc.funder_slots),
            None => Ok(&[]),
        }
    }

    pub fn account_kinds(&self) -> Result<&'a [AccountKindV1], SpecError> {
        match self.declarations_doc()? {
            Some(doc) => self.table(doc.account_kinds),
            None => Ok(&[]),
        }
    }

    pub fn kind_authorities(&self, kind: &AccountKindV1) -> Result<&'a [AuthorityV1], SpecError> {
        let authorities: &'a [AuthorityV1] = match self.declarations_doc()? {
            Some(doc) => self.table(doc.authorities)?,
            None => &[],
        };

        authorities.get(kind.authorities.within(authorities.len())?).ok_or(SpecError::OutOfBounds)
    }

    /// A slot's program and a kind's owner are an address or an account. A prefix and a discriminator
    /// hold at most 8 bytes. A kind has a name that a signer reads and at least one authority, and
    /// each key fits after its tag in a `u16` offset. A flow, a read, and remote outputs build no
    /// instructions, so they declare nothing.
    pub(super) fn validate_declarations(&self, counts: Counts) -> Result<(), SpecError> {
        let slots = self.funder_slots()?;
        let kinds = self.account_kinds()?;
        let builds = !matches!(self.recipe()?, RecipeKind::Flow | RecipeKind::Read | RecipeKind::RemoteOutputs);

        if !builds && !(slots.is_empty() && kinds.is_empty()) {
            return Err(SpecError::BadRecipe);
        }

        slots.iter().try_for_each(|slot| {
            check_program(counts, slot.program)?;
            check_len(self.text(slot.data_prefix)?, MAX_MATCH_BYTES)
        })?;

        kinds.iter().try_for_each(|kind| self.check_kind(counts, kind))
    }

    fn check_kind(&self, counts: Counts, kind: &AccountKindV1) -> Result<(), SpecError> {
        let name = self.text(kind.name)?;

        if name.is_empty() || name.len() > MAX_KIND_NAME_BYTES || !crate::text::signable_literal(name) {
            return Err(SpecError::BadText);
        }

        check_program(counts, kind.owner)?;
        check_len(self.text(kind.discriminator)?, MAX_MATCH_BYTES)?;

        let authorities = self.kind_authorities(kind)?;

        if authorities.is_empty() {
            return Err(SpecError::BadIndex);
        }

        authorities.iter().try_for_each(|authority| {
            let tag = self.text(authority.tag)?;
            check_len(tag, MAX_TAG_BYTES)?;

            let tag_len = u16::try_from(tag.len()).map_err(|_| SpecError::BadCode)?;
            let offset = authority.offset.get();
            let fits = offset >= tag_len && offset.checked_add(KEY_BYTES).is_some();

            match fits {
                true => Ok(()),
                false => Err(SpecError::BadCode),
            }
        })
    }
}

fn check_program(counts: Counts, program: ValueRefV1) -> Result<(), SpecError> {
    let program = ValueRef::try_from(program)?;

    if !matches!(program.source, ValueSource::Address | ValueSource::Account) {
        return Err(SpecError::BadIndex);
    }

    counts.check_value(program)
}

fn check_len(bytes: &[u8], max: usize) -> Result<(), SpecError> {
    match bytes.len() <= max {
        true => Ok(()),
        false => Err(SpecError::BadCode),
    }
}
