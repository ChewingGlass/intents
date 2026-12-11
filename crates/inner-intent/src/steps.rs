//! The checked instructions of a begun intent, run one step at a time. A call of another program
//! runs here as the PDA. A call of the program that runs the intent goes back to that program, so
//! that it can invoke itself through the handle of an account that it holds, such as Anchor's
//! `try_cpi_handle_mut`. The program lists the discriminators of the calls that it allows, and
//! every other call of itself stays refused, such as a nested execute.

use alloc::vec::Vec;

use pinocchio::error::ProgramError;
use pinocchio::{AccountView, Address};
use sdp_intents_spec::builder::{IndexedInstruction, IndexedInstructions};

use crate::{InnerError, InnerIntent, PdaSigner};

/// The instructions that a begun intent has not run yet. Only [`crate::BegunIntent::steps`] makes
/// one, after it checks the signers of every instruction.
#[must_use = "the intent's checks hold only after `end_intent`, which the last step calls"]
pub struct Steps<'a> {
    intent: InnerIntent<'a>,
    signer: PdaSigner<'a>,
    indexed: &'a [AccountView],
    instructions: IndexedInstructions<'a>,
    own_calls: &'a [[u8; 8]],
    ended: bool,
}

/// What the program does next.
#[must_use]
pub enum Step<'a> {
    /// An allowed call of the program itself. The program invokes it as the PDA, then asks for the
    /// next step.
    Own(OwnCall<'a>),
    /// Every instruction ran, and `end_intent` evaluated the guards.
    Ended(IntentEnded),
}

/// Proof that `end_intent` ran. Only [`Steps::advance`] makes one.
#[must_use = "the program continues only after the intent ended"]
pub struct IntentEnded(());

/// A call of the program that runs the intent, with each account in its order and role.
pub struct OwnCall<'a> {
    pub data: &'a [u8],
    pub accounts: Vec<OwnCallAccount>,
}

pub struct OwnCallAccount {
    pub view: AccountView,
    pub writable: bool,
    /// Only the PDA or an account that is new before the span signs (`check_signers`).
    pub signer: bool,
}

impl<'a> Steps<'a> {
    pub(crate) fn new(
        intent: InnerIntent<'a>,
        signer: PdaSigner<'a>,
        indexed: &'a [AccountView],
        instructions: IndexedInstructions<'a>,
        own_calls: &'a [[u8; 8]],
    ) -> Self {
        Self { intent, signer, indexed, instructions, own_calls, ended: false }
    }

    /// Runs the calls of other programs up to the next allowed own call, and returns it. After the
    /// last instruction it calls `end_intent`. A step after the end is refused.
    pub fn advance(&mut self) -> Result<Step<'a>, ProgramError> {
        if self.ended {
            return Err(InnerError::BadData.into());
        }

        for instruction in self.instructions.by_ref() {
            let instruction = instruction.map_err(|_| InnerError::BadData)?;

            if let Some(own) = own_call(&self.intent, self.indexed, self.own_calls, &instruction)? {
                return Ok(Step::Own(own));
            }

            self.intent.invoke(&self.signer, &instruction, self.indexed)?;
        }

        self.ended = true;
        self.intent.end(self.indexed)?;

        Ok(Step::Ended(IntentEnded(())))
    }
}

/// The call, when it calls the program that runs the intent with an allowed discriminator.
/// `None` for a call of another program. An own call with another discriminator is refused.
fn own_call<'a>(
    intent: &InnerIntent<'a>,
    indexed: &'a [AccountView],
    own_calls: &[[u8; 8]],
    instruction: &IndexedInstruction<'a>,
) -> Result<Option<OwnCall<'a>>, ProgramError> {
    let view = |index: u8| indexed.get(usize::from(index)).copied().ok_or(InnerError::WrongAccount);
    let program = view(instruction.program)?;

    match Callee::of(program.address(), intent.program(), instruction.data, own_calls)? {
        Callee::Other => return Ok(None),
        Callee::AllowedOwn => {}
    }

    let accounts = instruction
        .accounts
        .iter()
        .map(|meta| {
            let role = meta.role().map_err(|_| InnerError::BadData)?;

            Ok(OwnCallAccount { view: view(meta.account)?, writable: role.writable(), signer: role.signer() })
        })
        .collect::<Result<Vec<_>, InnerError>>()?;

    Ok(Some(OwnCall { data: instruction.data, accounts }))
}

/// Which program an instruction calls, as the steps treat it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Callee {
    Other,
    /// The program that runs the intent, with a discriminator that it allows.
    AllowedOwn,
}

impl Callee {
    fn of(program: &Address, own: &Address, data: &[u8], own_calls: &[[u8; 8]]) -> Result<Self, InnerError> {
        if program != own {
            return Ok(Self::Other);
        }

        match own_calls.iter().any(|discriminator| data.starts_with(discriminator)) {
            true => Ok(Self::AllowedOwn),
            false => Err(InnerError::CallsCaller),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: Address = Address::new_from_array([1; 32]);
    const OTHER: Address = Address::new_from_array([2; 32]);
    const PROPOSE_OWNER: [u8; 8] = [90, 57, 141, 110, 196, 241, 172, 39];
    const EXECUTE: [u8; 8] = [130, 221, 242, 154, 13, 193, 189, 29];

    #[test]
    fn a_call_of_another_program_is_never_handed_back() {
        for own_calls in [&[][..], &[PROPOSE_OWNER]] {
            assert_eq!(Callee::of(&OTHER, &OWN, &PROPOSE_OWNER, own_calls), Ok(Callee::Other));
            assert_eq!(Callee::of(&OTHER, &OWN, &[], own_calls), Ok(Callee::Other));
        }
    }

    #[test]
    fn an_own_call_needs_an_allowed_discriminator() {
        let data = [&PROPOSE_OWNER[..], &[7; 40]].concat();

        assert_eq!(Callee::of(&OWN, &OWN, &data, &[PROPOSE_OWNER]), Ok(Callee::AllowedOwn));
        assert_eq!(Callee::of(&OWN, &OWN, &data, &[EXECUTE, PROPOSE_OWNER]), Ok(Callee::AllowedOwn));
        assert_eq!(Callee::of(&OWN, &OWN, &data, &[]), Err(InnerError::CallsCaller));
        assert_eq!(Callee::of(&OWN, &OWN, &EXECUTE, &[PROPOSE_OWNER]), Err(InnerError::CallsCaller));
    }

    /// Data shorter than a discriminator, or one that only starts like it, never passes.
    #[test]
    fn a_partial_discriminator_is_refused() {
        let [head @ .., _] = PROPOSE_OWNER;

        assert_eq!(Callee::of(&OWN, &OWN, &head, &[PROPOSE_OWNER]), Err(InnerError::CallsCaller));
        assert_eq!(Callee::of(&OWN, &OWN, &[], &[PROPOSE_OWNER]), Err(InnerError::CallsCaller));
        let mut changed = PROPOSE_OWNER;
        changed[7] ^= 1;
        assert_eq!(Callee::of(&OWN, &OWN, &changed, &[PROPOSE_OWNER]), Err(InnerError::CallsCaller));
    }
}
