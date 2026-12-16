//! The addresses of a stated intent's new accounts (`DESIGN.md`, 4.21).
//!
//! A program that runs a stated intent later can sign for an account only by seeds, such as a
//! multisig's signers for one stored transaction. So each signer input of the stated intent other than the
//! stated payer is the program address of `seeds` and one more byte: `first` plus the input's place
//! among those inputs. A client sets each one that a request leaves out, and the builder refuses any
//! other address.

use bytemuck::{Pod, Zeroable};

use super::view::Implementation;
use crate::values::counts::Counts;
use crate::wire::{Checked, Range, Seeds};
use crate::{SpecError, ValueRef};

/// `program` is none when the implementation declares no stated signers.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StatedSignersV1 {
    pub program: Checked<ValueRef, 2>,
    pub seeds: Range<Seeds>,
    pub first_signer_seed: u8,
}

const _: () = assert!(core::mem::size_of::<StatedSignersV1>() == 5);
const _: () = assert!(core::mem::offset_of!(StatedSignersV1, seeds) == 2);
const _: () = assert!(core::mem::offset_of!(StatedSignersV1, first_signer_seed) == 4);
const _: () = assert!(core::mem::align_of::<StatedSignersV1>() == 1);

/// A decoded [`StatedSignersV1`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatedSigners {
    pub program: ValueRef,
    pub seeds: Range<Seeds>,
    pub first_signer_seed: u8,
}

impl<'a> Implementation<'a> {
    /// The stated signers, or `None` when the implementation declares none.
    pub fn stated_signers(&self) -> Result<Option<StatedSigners>, SpecError> {
        let doc = &self.fixed().stated_signers;
        let program = doc.program.get()?;

        if program.is_none() {
            return match *doc == StatedSignersV1::default() {
                true => Ok(None),
                false => Err(SpecError::BadCode),
            };
        }

        Ok(Some(StatedSigners { program, seeds: doc.seeds, first_signer_seed: doc.first_signer_seed }))
    }

    /// The program is an address or an account, each seed is a seed of an account, and an account
    /// pays for the stated intent, which leaves out its own address.
    pub(super) fn validate_stated_signers(&self, counts: Counts) -> Result<(), SpecError> {
        let Some(signers) = self.stated_signers()? else { return Ok(()) };

        if !matches!(signers.program, ValueRef::ImplementationAddress(_) | ValueRef::Account(_)) {
            return Err(SpecError::BadIndex);
        }

        counts.check_value(signers.program)?;

        if self.stated_payer()?.is_none() {
            return Err(SpecError::BadRecipe);
        }

        self.seeds_in(signers.seeds)?.iter().try_for_each(|seed| self.check_segment(counts, seed))
    }
}
