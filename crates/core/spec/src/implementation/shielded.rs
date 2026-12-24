//! A shielded recipe states what a spend does (`DESIGN.md`, 4.17): the notes that it creates, the
//! public amounts that it deposits, and the public amounts that it withdraws. Each is an instruction
//! of the pool, notes first, then deposits, then withdrawals. The fixed part holds the protocol, the
//! counts, and the circuit.

use bytemuck::{Pod, Zeroable};

use super::account::AddressSource;
use super::document_ref::DocumentRefV1;
use super::entries::{RecipeKind, SegmentV1};
use super::segment::Segment;
use super::view::Implementation;
use crate::wire::code::wire_code;
use crate::wire::{Checked, IndexSet, Inputs};
use crate::{SpecError, ValueRef};

wire_code! {
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
    pub enum ShieldedProtocol {
        /// Solana Privacy Rings, by Helius.
        PrivacyRings = 1,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ShieldedV1 {
    pub protocol: Checked<ShieldedProtocol, 1>,
    pub deposits: u8,
    pub withdrawals: u8,
    /// The circuit document that the spender proves with, at its exact version.
    pub circuit: DocumentRefV1,
}

/// What each instruction of a shielded recipe states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShieldedEntry {
    /// A note that the spend creates. Its account is the owner.
    Note,
    /// A public amount that the spend takes from its account into the pool.
    Deposit,
    /// A public amount that the spend pays from the pool to its account.
    Withdrawal,
}

impl Implementation<'_> {
    /// The protocol, the counts, and the circuit pin of a shielded recipe, or `None` for another
    /// recipe.
    pub fn shielded(&self) -> Result<Option<&ShieldedV1>, SpecError> {
        Ok((self.recipe()? == RecipeKind::Shielded).then_some(&self.fixed().shielded))
    }

    pub fn shielded_protocol(&self) -> Result<Option<ShieldedProtocol>, SpecError> {
        self.shielded()?.map(|doc| doc.protocol.get()).transpose()
    }

    /// What the instruction at `index` states, or `None` past the last one.
    pub fn shielded_entry(&self, index: usize) -> Result<Option<ShieldedEntry>, SpecError> {
        let doc = self.shielded()?.ok_or(SpecError::BadRecipe)?;
        let count = self.instructions()?.len();
        let legs = usize::from(doc.deposits).checked_add(usize::from(doc.withdrawals)).ok_or(SpecError::BadRecipe)?;
        let notes = count.checked_sub(legs).ok_or(SpecError::BadRecipe)?;
        let deposits_end = notes.checked_add(usize::from(doc.deposits)).ok_or(SpecError::BadRecipe)?;

        Ok(match index {
            index if index >= count => None,
            index if index < notes => Some(ShieldedEntry::Note),
            index if index < deposits_end => Some(ShieldedEntry::Deposit),
            _ => Some(ShieldedEntry::Withdrawal),
        })
    }
}

/// The inputs of a shielded recipe that only its notes read. A note's asset and amount are hidden by
/// the pool, so they never go onchain: `execute` gets the intent with them blanked. An input that a
/// deposit, a withdrawal, or an account reads is public anyway, and stays.
impl Implementation<'_> {
    pub fn private_inputs(&self) -> Result<IndexSet<Inputs>, SpecError> {
        if self.shielded()?.is_none() {
            return Ok(IndexSet::EMPTY);
        }

        let mut noted = IndexSet::EMPTY;
        let mut public = IndexSet::EMPTY;

        for (index, instruction) in self.instructions()?.iter().enumerate() {
            let read = inputs_of(self.instruction_segments(instruction)?)?;

            match self.shielded_entry(index)? {
                Some(ShieldedEntry::Note) => noted = noted.union(read),
                _ => public = public.union(read),
            }
        }

        for account in self.accounts()? {
            let read = match account.address()? {
                AddressSource::Value { value, .. } => with(IndexSet::EMPTY, value)?,
                AddressSource::Static { .. } | AddressSource::AccountBytes { .. } => IndexSet::EMPTY,
                AddressSource::Pda { program, seeds, .. } => with(inputs_of(self.seeds_in(seeds)?)?, program)?,
                AddressSource::Ata { owner, mint, token_program } => {
                    [owner, mint, token_program].into_iter().try_fold(IndexSet::EMPTY, with)?
                }
            };

            public = public.union(read);
        }

        Ok(noted.difference(public))
    }
}

fn inputs_of(segments: &[SegmentV1]) -> Result<IndexSet<Inputs>, SpecError> {
    segments.iter().try_fold(IndexSet::EMPTY, |read, segment| match segment.decode()? {
        Segment::Reference { value, .. } => with(read, value),
        Segment::Literal { .. } | Segment::AccountBytes { .. } => Ok(read),
    })
}

/// `read` with the interface input that `value` names. An interface with more than 64 inputs has
/// no private input to track, so it fails rather than read as public.
fn with(read: IndexSet<Inputs>, value: ValueRef) -> Result<IndexSet<Inputs>, SpecError> {
    match value.input() {
        Some(input) => read.with(input),
        None => Ok(read),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_pinned() {
        assert_eq!(core::mem::size_of::<ShieldedV1>(), 3 + 74);
    }
}
