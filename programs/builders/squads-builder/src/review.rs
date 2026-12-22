//! How far one member reviewed one batch. The builder approves a batch in parts, and each part records
//! the transactions that the member's text stated. The last part requires the count of the earlier
//! ones, then casts the vote. Squads adds no transaction to a batch that takes votes, and it never
//! uses an index again, so a count stays true for as long as its proposal is active.

use core::ops::RangeInclusive;

use anchor_lang::prelude::*;
use anchor_lang::{FixedVec, InstructionData};
use intents_builder::account::ProgramAccount;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, BuildError, Meta};

use crate::instructions::RecordReviewArgs;

pub const REVIEW_SEED: &[u8] = b"review";

/// The member read the transactions `1..=count`. Its address is the PDA of `REVIEW_SEED`, the
/// proposal and the member.
///
/// A build writes its result into any writable account of this program that its caller passes last.
/// This account is shorter than every result, so that write fails.
#[account]
pub struct ReviewV1 {
    pub count: PodU32,
}

impl ProgramAccount for ReviewV1 {
    const OWNER: Address = crate::ID;
    const DISCRIMINATOR: &'static [u8] = <Self as Discriminator>::DISCRIMINATOR;
}

const _: () = {
    assert!(<ReviewV1 as Discriminator>::DISCRIMINATOR.len() == 8);
    assert!(core::mem::size_of::<ReviewV1>() == 4);
    assert!(core::mem::align_of::<ReviewV1>() == 1);
};

#[error_code]
pub enum ReviewError {
    #[msg("the proposal does not take votes")]
    NotActive,
    #[msg("the part does not start after the last transaction that the member reviewed")]
    OutOfOrder,
}

/// The review of one member, whose instructions a build returns.
pub struct Review<'a> {
    address: Address,
    proposal: &'a Address,
    member: &'a Address,
}

impl<'a> Review<'a> {
    pub fn of(
        build: &mut Build<'_>,
        proposal: &'a Address,
        member: &'a Address,
    ) -> core::result::Result<Self, BuildError> {
        let address = build.program_address(&[REVIEW_SEED, proposal.as_ref(), member.as_ref()], &crate::ID)?;

        Ok(Self { address, proposal, member })
    }

    pub fn record(&self, build: &mut Build<'_>, stated: RangeInclusive<u32>) -> core::result::Result<(), BuildError> {
        let args = RecordReviewArgs { first: *stated.start(), last: *stated.end() };
        let metas = [
            Meta::rent_payer(),
            Meta::signer(self.member),
            Meta::readonly(self.proposal),
            Meta::writable(&self.address),
            Meta::readonly(&SYSTEM),
        ];

        build.instruction(&crate::ID, &metas, &data_of(&crate::instruction::RecordReview { args })?)
    }

    /// The rent payer gets the rent back, because it pays for the review of an approval in one part.
    pub fn close(&self, build: &mut Build<'_>) -> core::result::Result<(), BuildError> {
        let metas = [
            Meta::rent_payer(),
            Meta::signer(self.member),
            Meta::readonly(self.proposal),
            Meta::writable(&self.address),
        ];

        build.instruction(&crate::ID, &metas, &data_of(&crate::instruction::CloseReview {})?)
    }
}

/// A discriminator, then at most the two numbers of `RecordReviewArgs`.
const MAX_DATA_LEN: usize = 16;

fn data_of(instruction: &impl InstructionData) -> core::result::Result<FixedVec<u8, MAX_DATA_LEN>, BuildError> {
    let mut data = FixedVec::new();
    instruction.try_write_data(&mut data).map_err(|_| BuildError::TooLarge)?;

    Ok(data)
}
