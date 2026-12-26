//! The calls of the `Passthrough` that runs as the wallet, written as the `IndexedInstructions` of
//! the registry's check. Each program and account is the index of the first tail account with its
//! address. Each role is the role that `Passthrough` gives the CPI: the flags of the transaction,
//! and the signer flag on every account whose address is the authority.

use alloc::vec::Vec;

use intents_engine::find_program_address;
use intents_spec::registry::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use intents_spec::{AccountRole, REGISTRY_PROGRAM};
use solana_address::Address;
use solana_program_error::ProgramError;

use crate::error::VectorTextError;
use crate::passthrough::{Call, Passthrough, SigningMode};
use crate::shape::Shape;
use crate::transaction::{Instruction, Meta};
use crate::vector::{is_close, is_wallet_instruction};
use crate::wallet::Wallet;
use crate::REGISTRY;

/// The program of the first call follows the sysvar and the wallet.
const FIRST_CALL: usize = 2;

/// The addresses of the wallet that the calls sign as, and the book that they may not write.
struct WalletAddresses<'a> {
    vector: &'a Address,
    system: &'a Address,
    /// The own label book of the wallet, when the text moves a lane.
    lane_book: Option<Address>,
}

impl<'a> WalletAddresses<'a> {
    fn of(wallet: &'a Wallet, has_lane: bool) -> Result<Self, ProgramError> {
        let own_book_seeds: &[&[u8]] = &[LABELS_SEED, wallet.system().as_ref(), &OWN_BOOK_NAME_HASH];

        Ok(Self { vector: wallet.address(), system: wallet.system(), lane_book: lane_book(has_lane, own_book_seeds)? })
    }
}

/// The registry check that the calls select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallsKind {
    /// The first call is the registry. `check_render` requires that it is the only call, an `execute`.
    Execute,
    /// A direct op, which `check_direct` compares. `Passthrough` signs as `authority`.
    Direct { authority: Address, closes_vector: bool },
}

pub struct PassedCalls {
    /// `IndexedInstructions` over the tail.
    pub indexed: Vec<u8>,
    pub kind: CallsKind,
}

impl PassedCalls {
    /// The calls of the `Passthrough` of `shape`, which signs as `wallet`.
    pub fn extract(shape: &Shape<'_>, wallet: &Wallet, tail: &[&Address]) -> Result<Self, ProgramError> {
        Self::of_operation(shape.operation(), &WalletAddresses::of(wallet, shape.has_lane())?, tail)
    }

    /// The mode of the `Passthrough` must match its first call. A Vector-mode call is a wallet
    /// instruction of Vector, and a System-mode call is not a call of Vector.
    fn of_operation(
        operation: &Instruction<'_>,
        wallet: &WalletAddresses<'_>,
        tail: &[&Address],
    ) -> Result<Self, ProgramError> {
        let passthrough = Passthrough::try_from(operation.data())?;
        let first_program = operation.key(FIRST_CALL)?;
        let mode = match first_program == operation.program_id() {
            true => SigningMode::Vector,
            false => SigningMode::System,
        };

        if mode != passthrough.mode {
            return Err(ProgramError::InvalidInstructionData);
        }

        let authority = match mode {
            SigningMode::Vector => wallet.vector,
            SigningMode::System => wallet.system,
        };
        let writer = CallWriter { operation, tail, mode, authority, lane_book: wallet.lane_book.as_ref() };
        let mut indexed = Vec::with_capacity(indexed_len_bound(operation));
        indexed.push(passthrough.call_count());
        let end = passthrough.calls().try_fold(FIRST_CALL, |at, call| writer.write(call?, at, &mut indexed))?;

        if end != operation.account_count() {
            return Err(ProgramError::InvalidInstructionData);
        }

        let kind = match first_program == &REGISTRY {
            true => CallsKind::Execute,
            false => CallsKind::Direct {
                authority: *authority,
                closes_vector: mode == SigningMode::Vector
                    && passthrough.calls().flatten().any(|call| is_close(call.data)),
            },
        };

        Ok(Self { indexed, kind })
    }
}

/// The longest `IndexedInstructions` of `operation`: two bytes for each account, and at most the
/// operation's data for the rest.
fn indexed_len_bound(operation: &Instruction<'_>) -> usize {
    operation.data().len().saturating_add(operation.account_count().saturating_mul(2))
}

struct CallWriter<'a> {
    operation: &'a Instruction<'a>,
    tail: &'a [&'a Address],
    mode: SigningMode,
    authority: &'a Address,
    lane_book: Option<&'a Address>,
}

impl CallWriter<'_> {
    /// Writes the call whose program is the operation's account at `at`. Answers the position after
    /// the call's accounts.
    fn write(&self, call: Call<'_>, at: usize, indexed: &mut Vec<u8>) -> Result<usize, ProgramError> {
        let program = self.operation.key(at)?;
        let is_vector = program == self.operation.program_id();
        if is_vector != (self.mode == SigningMode::Vector) || (is_vector && !is_wallet_instruction(call.data)) {
            return Err(ProgramError::InvalidInstructionData);
        }

        let first_account = at.checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;
        let end = first_account.checked_add(call.accounts).ok_or(ProgramError::ArithmeticOverflow)?;
        let count = u8::try_from(call.accounts).map_err(|_| ProgramError::InvalidInstructionData)?;
        let data_len = u16::try_from(call.data.len()).map_err(|_| ProgramError::InvalidInstructionData)?;
        indexed.extend_from_slice(&[self.index(program)?, count]);
        indexed.extend_from_slice(&data_len.to_le_bytes());

        for account in first_account..end {
            indexed.extend_from_slice(&self.entry(self.operation.meta(account)?)?);
        }

        indexed.extend_from_slice(call.data);

        Ok(end)
    }

    fn entry(&self, meta: Meta<'_>) -> Result<[u8; 2], ProgramError> {
        if meta.is_writable() && self.lane_book == Some(meta.key) {
            return Err(VectorTextError::LaneWritesOwnBook.into());
        }

        let role = AccountRole::new(meta.is_writable(), meta.is_signer() || meta.key == self.authority);

        Ok([self.index(meta.key)?, role.into()])
    }

    fn index(&self, address: &Address) -> Result<u8, ProgramError> {
        let position = self.tail.iter().position(|key| *key == address).ok_or(ProgramError::NotEnoughAccountKeys)?;

        u8::try_from(position).map_err(|_| ProgramError::InvalidInstructionData)
    }
}

/// The book that a lane text may not write, when the text has a lane. A failed search is an error,
/// so it never skips `LaneWritesOwnBook`.
fn lane_book(has_lane: bool, seeds: &[&[u8]]) -> Result<Option<Address>, ProgramError> {
    if !has_lane {
        return Ok(None);
    }

    let book = find_program_address(seeds, &REGISTRY_PROGRAM).ok_or(ProgramError::InvalidSeeds)?;

    Ok(Some(Address::new_from_array(book.0)))
}

#[cfg(test)]
mod tests;
