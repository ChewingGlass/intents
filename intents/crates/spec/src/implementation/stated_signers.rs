//! The addresses of a stated intent's new accounts (`DESIGN.md`, 4.21). Spec 1.10 adds them. Their
//! fixed part follows the declarations' fixed part in the extension area.
//!
//! A program that runs a stated intent later can sign for an account only by seeds, such as a
//! multisig's signers for one stored transaction. So each signer input of the stated intent other than the
//! stated payer is the program address of `seeds` and one more byte: `first` plus the input's place
//! among those inputs. A client sets each one that a request leaves out, and the builder refuses any
//! other address.

use bytemuck::{Pod, Zeroable};

use super::applies_messages::AppliesMessagesDocV1;
use super::build::BuildDocV1;
use super::compute::ComputeDocV1;
use super::declarations::DeclarationsDocV1;
use super::landed::LandedDocV1;
use super::names::NamesDocV1;
use super::read_bindings::ReadBindingsDocV1;
use super::view::Implementation;
use crate::counts::Counts;
use crate::region::Region;
use crate::{RangeV1, SpecError, ValueRef, ValueRefV1, ValueSource, NESTED_MINOR};

/// `program` is none when the implementation declares no stated signers.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StatedSignersDocV1 {
    pub program: ValueRefV1,
    pub seeds: RangeV1,
    pub first: u8,
}

const _: () = assert!(core::mem::size_of::<StatedSignersDocV1>() == 5);
const _: () = assert!(core::mem::offset_of!(StatedSignersDocV1, seeds) == 2);
const _: () = assert!(core::mem::offset_of!(StatedSignersDocV1, first) == 4);
const _: () = assert!(core::mem::align_of::<StatedSignersDocV1>() == 1);

/// A decoded [`StatedSignersDocV1`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatedSigners {
    pub program: ValueRef,
    pub seeds: RangeV1,
    pub first: u8,
}

impl<'a> Implementation<'a> {
    fn stated_signers_doc(&self) -> Result<Option<&'a StatedSignersDocV1>, SpecError> {
        if self.spec_minor() < NESTED_MINOR {
            return Ok(None);
        }

        let offset = [
            self.recipe_extension_len()?,
            core::mem::size_of::<NamesDocV1>(),
            core::mem::size_of::<LandedDocV1>(),
            core::mem::size_of::<BuildDocV1>(),
            core::mem::size_of::<ComputeDocV1>(),
            core::mem::size_of::<ReadBindingsDocV1>(),
            core::mem::size_of::<AppliesMessagesDocV1>(),
            core::mem::size_of::<DeclarationsDocV1>(),
        ]
        .into_iter()
        .fold(0usize, usize::saturating_add);

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    /// The stated signers, or `None` when the implementation declares none.
    pub fn stated_signers(&self) -> Result<Option<StatedSigners>, SpecError> {
        let Some(doc) = self.stated_signers_doc()? else { return Ok(None) };
        let program = ValueRef::try_from(doc.program)?;

        if program.source == ValueSource::None {
            return match *doc == StatedSignersDocV1::default() {
                true => Ok(None),
                false => Err(SpecError::BadCode),
            };
        }

        Ok(Some(StatedSigners { program, seeds: doc.seeds, first: doc.first }))
    }

    /// The program is an address or an account, each seed is a seed of an account, and an account
    /// pays for the stated intent, which leaves out its own address.
    pub(super) fn validate_stated_signers(&self, counts: Counts) -> Result<(), SpecError> {
        let Some(signers) = self.stated_signers()? else { return Ok(()) };

        if !matches!(signers.program.source, ValueSource::Address | ValueSource::Account) {
            return Err(SpecError::BadIndex);
        }

        counts.check_value(signers.program)?;

        if self.stated_payer()?.is_none() {
            return Err(SpecError::BadRecipe);
        }

        self.seeds(signers.seeds)?.iter().try_for_each(|seed| self.check_segment(counts, seed))
    }
}
