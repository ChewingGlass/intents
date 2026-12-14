use alloc::vec::Vec;
use core::num::NonZeroU64;
use core::ops::Range;

use pinocchio::sysvars::instructions::IntrospectedInstruction;
use pinocchio::{error::ProgramError, AccountView, Address, ProgramResult};
use sdp_intents_inner_intent::{FreshAccount, REGISTRY};
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use sdp_intents_spec::{AccountRole, END_INTENT};

use crate::error::VectorTextError;
use crate::{
    account::{ScopeAccount, Wallet},
    passthrough::{Call, Passthrough, SigningMode},
    relay,
    shape::{account, Shape},
};
use vector_signer::VectorInstruction;

const FIRST_CALL: usize = 2;

pub struct CheckedSpan {
    pub instructions: Vec<u8>,
    pub mode: SigningMode,
    pub fee: Option<NonZeroU64>,
    pub end: EndCall,
}

pub struct Terms<'a> {
    pub count: u8,
    pub writes: &'a [u8],
    pub payer: &'a Address,
    pub rent_payer: &'a Address,
    pub allow_relay: bool,
}

pub fn build(
    shape: &Shape<'_>,
    passthrough: Passthrough<'_>,
    accounts: &[AccountView],
    wallet: &Wallet<'_>,
    terms: Terms<'_>,
) -> Result<CheckedSpan, ProgramError> {
    let mode = if shape.operation.get_instruction_account_at(FIRST_CALL)?.key == *shape.operation.get_program_id() {
        SigningMode::Vector
    } else {
        SigningMode::System
    };

    if mode != passthrough.mode {
        return Err(ProgramError::InvalidInstructionData);
    }

    let authority = match mode {
        SigningMode::Vector => wallet.address(),
        SigningMode::System => wallet.system(),
    };
    let lane_book = shape.has_lane.then(|| {
        Address::find_program_address(&[LABELS_SEED, wallet.system().as_ref(), &OWN_BOOK_NAME_HASH], &REGISTRY).0
    });
    let mut span = Span {
        operation: &shape.operation,
        accounts,
        authority,
        mode,
        lane_book,
        rent_payer: terms.rent_payer,
        signer_named: false,
    };
    let mut at = FIRST_CALL;
    let mut writes = Writes::new(terms.writes);
    let mut indexed = alloc::vec![terms.count];
    let mut calls = passthrough.calls();

    for _ in 0..terms.count {
        let call = calls.next().ok_or(ProgramError::InvalidInstructionData)??;
        at = span.write_call(call, at, &mut writes, &mut indexed)?;
    }

    if !span.signer_named {
        return Err(ProgramError::InvalidInstructionData);
    }

    writes.finish()?;
    let end = EndCall::read(&shape.operation, calls.next().ok_or(ProgramError::InvalidInstructionData)??, at)?;
    let at = end.accounts.end;
    let extra = passthrough.call_count().checked_sub(terms.count).ok_or(ProgramError::InvalidInstructionData)?;
    let fee = match extra {
        1 if at == shape.operation.num_account_metas() => None,
        2 if terms.allow_relay && mode == SigningMode::System => {
            let transfer = calls.next().ok_or(ProgramError::InvalidInstructionData)??;

            Some(relay::read(shape, transfer, at, authority, terms.payer)?)
        }
        _ => return Err(ProgramError::InvalidInstructionData),
    };

    Ok(CheckedSpan { instructions: indexed, mode, fee, end })
}

pub struct EndCall {
    accounts: Range<usize>,
}

impl EndCall {
    fn read(operation: &IntrospectedInstruction<'_>, call: Call<'_>, at: usize) -> Result<Self, ProgramError> {
        if call.data != END_INTENT || account(operation, at)? != &REGISTRY {
            return Err(ProgramError::InvalidInstructionData);
        }

        let start = at.saturating_add(1);
        let end = start.saturating_add(call.accounts);

        Ok(Self { accounts: start..end })
    }

    pub fn check_accounts(
        &self,
        operation: &IntrospectedInstruction<'_>,
        fixed: [&AccountView; 2],
        guarded: &[AccountView],
        scope: ScopeAccount<'_>,
    ) -> ProgramResult {
        let [payer, _] = fixed;
        let guarded = guarded.iter().filter(|view| view.address() != payer.address());
        let assertions = fixed.into_iter().chain(guarded);
        let assertion_count = assertions.clone().count();
        let guard = scope.guard.into_iter().flatten().chain(scope.scope.filter(|_| scope.guard.is_some()));
        let guard_header_count = guard.clone().count();
        if (scope.guard.is_none() && self.accounts.len() != assertion_count)
            || self.accounts.len() < assertion_count.saturating_add(guard_header_count)
        {
            return Err(ProgramError::InvalidInstructionData);
        }

        for (index, view) in self.accounts.clone().zip(assertions) {
            let meta = operation.get_instruction_account_at(index)?;
            if &meta.key != view.address() || !meta.is_writable() {
                return Err(ProgramError::InvalidInstructionData);
            }
        }

        for (index, view) in self.accounts.clone().skip(assertion_count).zip(guard) {
            if account(operation, index)? != view.address() {
                return Err(ProgramError::InvalidInstructionData);
            }
        }

        Ok(())
    }
}

struct Span<'a, 's, 'w> {
    operation: &'s IntrospectedInstruction<'a>,
    accounts: &'s [AccountView],
    authority: &'w Address,
    mode: SigningMode,
    lane_book: Option<Address>,
    rent_payer: &'s Address,
    signer_named: bool,
}

impl Span<'_, '_, '_> {
    fn write_call(
        &mut self,
        call: Call<'_>,
        mut at: usize,
        writes: &mut Writes<'_>,
        indexed: &mut Vec<u8>,
    ) -> Result<usize, ProgramError> {
        let program = self.operation.get_instruction_account_at(at)?.key;
        let is_vector = &program == self.operation.get_program_id();
        if is_vector != (self.mode == SigningMode::Vector) || (is_vector && !wallet_instruction(call.data)) {
            return Err(ProgramError::InvalidInstructionData);
        }

        let program = self.resolve(&program)?;
        if !program.view.executable() {
            return Err(ProgramError::IncorrectProgramId);
        }

        let count = u8::try_from(call.accounts).map_err(|_| ProgramError::InvalidInstructionData)?;
        let len = u16::try_from(call.data.len()).map_err(|_| ProgramError::InvalidInstructionData)?;
        indexed.extend_from_slice(&[program.index, count]);
        indexed.extend_from_slice(&len.to_le_bytes());
        at = at.checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;

        for _ in 0..count {
            let actual = self.operation.get_instruction_account_at(at)?;
            let signs = &actual.key == self.authority;
            self.signer_named |= signs;
            let account = self.resolve(&actual.key)?;
            let writable = writes.read()?;

            if actual.is_signer()
                && !signs
                && &actual.key != self.rent_payer
                && FreshAccount::of(account.view).is_none()
            {
                return Err(VectorTextError::SignerNotNew.into());
            }

            if (writable && !actual.is_writable()) || (account.view.is_writable() != actual.is_writable()) {
                return Err(VectorTextError::WrongWritable.into());
            }

            if actual.is_writable() && self.lane_book.as_ref() == Some(&actual.key) {
                return Err(VectorTextError::LaneWritesOwnBook.into());
            }

            let role = AccountRole::new(writable, signs || actual.is_signer());
            indexed.extend_from_slice(&[account.index, role.into()]);
            at = at.checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;
        }

        indexed.extend_from_slice(call.data);

        Ok(at)
    }

    fn resolve(&self, address: &Address) -> Result<Resolved<'_>, ProgramError> {
        let (index, view) = self
            .accounts
            .iter()
            .enumerate()
            .find(|(_, view)| view.address() == address)
            .ok_or(ProgramError::NotEnoughAccountKeys)?;
        let index = u8::try_from(index).map_err(|_| ProgramError::InvalidInstructionData)?;

        Ok(Resolved { index, view })
    }
}

#[allow(clippy::as_conversions, reason = "Vector defines a repr(u8) wire discriminator")]
fn wallet_instruction(data: &[u8]) -> bool {
    let Some(tag) = data.first() else { return false };
    [
        VectorInstruction::Migrate as u8,
        VectorInstruction::Withdraw as u8,
        VectorInstruction::Close as u8,
        VectorInstruction::CloseNonce as u8,
    ]
    .contains(tag)
}

struct Resolved<'a> {
    index: u8,
    view: &'a AccountView,
}

struct Writes<'a> {
    remaining: &'a [u8],
    byte: u8,
    left: u8,
}

impl<'a> Writes<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { remaining: bytes, byte: 0, left: 0 }
    }

    fn read(&mut self) -> Result<bool, ProgramError> {
        if self.left == 0 {
            let (&byte, rest) = self.remaining.split_first().ok_or(ProgramError::InvalidInstructionData)?;
            self.remaining = rest;
            self.byte = byte;
            self.left = 8;
        }

        let writable = self.byte & 1 != 0;
        self.byte >>= 1;
        self.left = self.left.saturating_sub(1);

        Ok(writable)
    }

    fn finish(self) -> ProgramResult {
        if !self.remaining.is_empty() || self.byte != 0 {
            return Err(ProgramError::InvalidInstructionData);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writable_bits_require_a_complete_bitmap_with_zero_padding() -> ProgramResult {
        let mut writes = Writes::new(&[5]);
        assert!(writes.read()?);
        assert!(!writes.read()?);
        assert!(writes.read()?);
        writes.finish()?;

        assert!(Writes::new(&[0]).finish().is_err());
        assert!(Writes::new(&[]).read().is_err());
        let mut writes = Writes::new(&[0b1000_0000]);
        assert!(!writes.read()?);
        assert!(writes.finish().is_err());

        Ok(())
    }
}
