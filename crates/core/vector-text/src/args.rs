use solana_program_error::ProgramError;

use crate::error::VectorTextError;

pub struct VerifyArgs<'a> {
    pub issued_at: u64,
    pub envelope: &'a [u8],
    pub invocation: &'a [u8],
    pub signature: &'a [u8],
}

pub struct CancelArgs<'a> {
    pub envelope: &'a [u8],
    pub signature: &'a [u8],
}

pub enum Request<'a> {
    Intent(VerifyArgs<'a>),
    Cancel(CancelArgs<'a>),
}

impl<'a> VerifyArgs<'a> {
    pub fn read(data: &'a [u8], signature_len: usize) -> Result<Self, ProgramError> {
        let (issued_at, rest) = data.split_first_chunk::<8>().ok_or(ProgramError::InvalidInstructionData)?;
        let (envelope_len, rest) = rest.split_first_chunk::<2>().ok_or(ProgramError::InvalidInstructionData)?;
        let (envelope, rest) = rest
            .split_at_checked(usize::from(u16::from_le_bytes(*envelope_len)))
            .ok_or(ProgramError::InvalidInstructionData)?;
        let invocation_len = rest.len().checked_sub(signature_len).ok_or(ProgramError::InvalidInstructionData)?;
        let (invocation, signature) =
            rest.split_at_checked(invocation_len).ok_or(ProgramError::InvalidInstructionData)?;

        Ok(Self { issued_at: u64::from_le_bytes(*issued_at), envelope, invocation, signature })
    }

    /// Every intent has a nonempty compact invocation, so an empty one marks a cancel.
    pub fn request(self) -> Result<Request<'a>, ProgramError> {
        if !self.invocation.is_empty() {
            return Ok(Request::Intent(self));
        }

        if self.issued_at != 0 {
            return Err(VectorTextError::CancelArguments.into());
        }

        Ok(Request::Cancel(CancelArgs { envelope: self.envelope, signature: self.signature }))
    }
}

/// The data of `BeginFlowStep` after its tag. `Verify` reads the same data of each later step.
pub struct StepArgs<'a> {
    pub issued_at: u64,
    text_hash: &'a [u8; 32],
    pub invocation: &'a [u8],
}

impl<'a> StepArgs<'a> {
    pub fn read(data: &'a [u8]) -> Result<Self, ProgramError> {
        let (issued_at, rest) = data.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;
        let (text_hash, invocation) = rest.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;

        Ok(Self { issued_at: u64::from_le_bytes(*issued_at), text_hash, invocation })
    }

    /// Refuses a step whose text differs from the one that the owner signed in the flow.
    pub fn check_text(&self, text: &[u8]) -> Result<(), ProgramError> {
        if solana_sha256_hasher::hash(text).as_ref() != self.text_hash {
            return Err(ProgramError::InvalidInstructionData);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;
    use crate::text::vector_cancel_message;
    use crate::Cluster;

    fn data(issued_at: u64, invocation: &[u8]) -> Vec<u8> {
        [&issued_at.to_le_bytes()[..], &[1, 0, 7], invocation, &[9; 4]].concat()
    }

    #[test]
    fn an_empty_invocation_is_a_cancel() {
        let data = data(0, &[]);
        let Ok(Request::Cancel(cancel)) = VerifyArgs::read(&data, 4).and_then(VerifyArgs::request) else {
            panic!("expected a cancel");
        };

        assert_eq!((cancel.envelope, cancel.signature), (&[7][..], &[9; 4][..]));
    }

    #[test]
    fn a_cancel_refuses_a_window() {
        let data = data(1, &[]);
        let request = VerifyArgs::read(&data, 4).and_then(VerifyArgs::request);

        assert!(matches!(request, Err(error) if error == VectorTextError::CancelArguments.into()));
    }

    #[test]
    fn an_invocation_is_an_intent() {
        let data = data(5, &[3]);
        let request = VerifyArgs::read(&data, 4).and_then(VerifyArgs::request);

        assert!(matches!(request, Ok(Request::Intent(args)) if args.issued_at == 5 && args.invocation == [3]));
    }

    /// `apps/wallet/src/devnet/cancel.test.ts` pins the same texts.
    #[test]
    fn the_cancel_text_names_the_lane_and_has_no_window() {
        let lane = intents_spec::Address([1; 32]);
        let suffix = "\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR";

        assert_eq!(
            vector_cancel_message(Cluster::Devnet, None, &[2; 32], None),
            alloc::format!("cancel every unsent text{suffix}")
        );
        assert_eq!(
            vector_cancel_message(Cluster::Devnet, Some(&lane), &[2; 32], None),
            alloc::format!("cancel every unsent text in lane 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi{suffix}")
        );
    }

    #[test]
    fn a_relayed_cancel_text_has_the_relay_line_before_the_network() {
        let recipient = intents_spec::Address([1; 32]);
        let fee = intents_bunker_text::RelayFee {
            mint: intents_spec::Address::default(),
            amount: core::num::NonZeroU64::MIN.saturating_add(4_999),
            recipient,
        };

        assert_eq!(
            vector_cancel_message(Cluster::Devnet, None, &[2; 32], Some(&fee)),
            "cancel every unsent text\nRelay: 0.000005 SOL to 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR"
        );
    }
}
