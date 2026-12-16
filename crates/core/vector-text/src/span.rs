//! The span that a `Passthrough` runs as the wallet, rebuilt as the indexed instructions of the
//! registry's check.

use alloc::vec::Vec;
use core::num::NonZeroU64;
use core::ops::Range;

use intents_spec::registry::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use intents_spec::{AccountRole, END_INTENT};
use solana_address::Address;
use solana_program_error::ProgramError;

use crate::accounts::{PassedAccount, ScopeRoles};
use crate::error::VectorTextError;
use crate::passthrough::{Call, Passthrough, SigningMode};
use crate::shape::Shape;
use crate::transaction::Instruction;
use crate::vector::{is_close, is_wallet_instruction};
use crate::wallet::Wallet;
use crate::{relay, REGISTRY};

const FIRST_CALL: usize = 2;

pub struct CheckedSpan {
    pub instructions: Vec<u8>,
    pub mode: SigningMode,
    pub closes_vector: bool,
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
    accounts: &[PassedAccount],
    wallet: &Wallet,
    terms: Terms<'_>,
) -> Result<CheckedSpan, ProgramError> {
    let mode = match shape.operation.key(FIRST_CALL)? == shape.operation.program_id() {
        true => SigningMode::Vector,
        false => SigningMode::System,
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
        closes_vector: false,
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
        1 if at == shape.operation.account_count() => None,
        2 if terms.allow_relay && mode == SigningMode::System => {
            let transfer = calls.next().ok_or(ProgramError::InvalidInstructionData)??;

            Some(relay::read(shape, transfer, at, authority, terms.payer)?)
        }
        _ => return Err(ProgramError::InvalidInstructionData),
    };

    Ok(CheckedSpan { instructions: indexed, mode, fee, end, closes_vector: span.closes_vector })
}

/// The registry's `end_intent` call that ends the span, and the range of its accounts.
pub struct EndCall {
    accounts: Range<usize>,
}

impl EndCall {
    fn read(operation: &Instruction<'_>, call: Call<'_>, at: usize) -> Result<Self, ProgramError> {
        if call.data != END_INTENT || operation.key(at)? != &REGISTRY {
            return Err(ProgramError::InvalidInstructionData);
        }

        let start = at.saturating_add(1);
        let end = start.saturating_add(call.accounts);

        Ok(Self { accounts: start..end })
    }

    /// Refuses an `end_intent` that does not list the fee payer, the scratch account and each guarded
    /// account as writable, and then the guard's accounts.
    pub fn check_accounts<'g>(
        &self,
        operation: &Instruction<'_>,
        fixed: [&'g Address; 2],
        guarded: impl Iterator<Item = &'g Address> + Clone,
        scope: &ScopeRoles,
    ) -> Result<(), ProgramError> {
        let [payer, _] = fixed;
        let guarded = guarded.filter(|address| *address != payer);
        let assertions = fixed.into_iter().chain(guarded);
        let assertion_count = assertions.clone().count();
        let guard = scope.guard.iter().flatten().chain(scope.scope.iter().filter(|_| scope.guard.is_some()));
        let guard_header_count = guard.clone().count();
        if (scope.guard.is_none() && self.accounts.len() != assertion_count)
            || self.accounts.len() < assertion_count.saturating_add(guard_header_count)
        {
            return Err(ProgramError::InvalidInstructionData);
        }

        for (index, address) in self.accounts.clone().zip(assertions) {
            let meta = operation.meta(index)?;
            if meta.key != address || !meta.is_writable() {
                return Err(ProgramError::InvalidInstructionData);
            }
        }

        for (index, address) in self.accounts.clone().skip(assertion_count).zip(guard) {
            if operation.key(index)? != address {
                return Err(ProgramError::InvalidInstructionData);
            }
        }

        Ok(())
    }
}

struct Span<'s, 'w> {
    operation: &'s Instruction<'s>,
    accounts: &'s [PassedAccount],
    authority: &'w Address,
    mode: SigningMode,
    lane_book: Option<Address>,
    rent_payer: &'s Address,
    signer_named: bool,
    closes_vector: bool,
}

impl Span<'_, '_> {
    fn write_call(
        &mut self,
        call: Call<'_>,
        mut at: usize,
        writes: &mut Writes<'_>,
        indexed: &mut Vec<u8>,
    ) -> Result<usize, ProgramError> {
        let program = self.operation.key(at)?;
        let is_vector = program == self.operation.program_id();
        if is_vector != (self.mode == SigningMode::Vector) || (is_vector && !is_wallet_instruction(call.data)) {
            return Err(ProgramError::InvalidInstructionData);
        }

        self.closes_vector |= is_vector && is_close(call.data);
        let program = self.resolve(program)?;
        if !program.account.executable {
            return Err(ProgramError::IncorrectProgramId);
        }

        let count = u8::try_from(call.accounts).map_err(|_| ProgramError::InvalidInstructionData)?;
        let len = u16::try_from(call.data.len()).map_err(|_| ProgramError::InvalidInstructionData)?;
        indexed.extend_from_slice(&[program.index, count]);
        indexed.extend_from_slice(&len.to_le_bytes());
        at = at.checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;

        for _ in 0..count {
            let actual = self.operation.meta(at)?;
            let signs = actual.key == self.authority;
            self.signer_named |= signs;
            let account = self.resolve(actual.key)?;
            let writable = writes.read()?;

            if actual.is_signer() && !signs && actual.key != self.rent_payer && !account.account.new_signer {
                return Err(VectorTextError::SignerNotNew.into());
            }

            if (writable && !actual.is_writable()) || (account.account.writable != actual.is_writable()) {
                return Err(VectorTextError::WrongWritable.into());
            }

            if actual.is_writable() && self.lane_book.as_ref() == Some(actual.key) {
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
        let (index, account) = self
            .accounts
            .iter()
            .enumerate()
            .find(|(_, account)| &account.address == address)
            .ok_or(ProgramError::NotEnoughAccountKeys)?;
        let index = u8::try_from(index).map_err(|_| ProgramError::InvalidInstructionData)?;

        Ok(Resolved { index, account })
    }
}

struct Resolved<'a> {
    index: u8,
    account: &'a PassedAccount,
}

/// The writable bit of each span account, in order, eight to a byte from the lowest bit.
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

    fn finish(self) -> Result<(), ProgramError> {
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
    fn writable_bits_require_a_complete_bitmap_with_zero_padding() -> Result<(), ProgramError> {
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
