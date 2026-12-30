use alloc::vec::Vec;
use core::borrow::Borrow;

use anchor_lang::wincode::config::{serialize_into, serialized_size};
use anchor_lang::{AnchorSerialize, Context, TryAccounts, BORSH_CONFIG};
use bytemuck::bytes_of;
use intents_spec::builder::PassedAccountIndex;
use pinocchio::account::AccountView;
use pinocchio::address::Address;
use pinocchio::cpi::{set_return_data, MAX_RETURN_DATA};

const _: () = assert!(intents_spec::builder::MAX_RETURN_DATA == MAX_RETURN_DATA);
use solana_instruction::syscalls::get_stack_height;

use crate::address::{from_spec, to_spec};
use crate::layout::{self, PassedPositions, Section, Written};
use crate::meta::RENT_PAYER;
use crate::refusal::{Requested, Stop};
use crate::result_account::{self, PassedRole};
use crate::run_first::RunFirst;
use crate::{BuildError, Meta, Outputs};

/// The stack height of a top-level instruction. A builder runs there only in a simulation.
const TRANSACTION_LEVEL_STACK_HEIGHT: usize = 1;

/// The result of one builder instruction, as the handler adds to it.
pub struct Build<'a> {
    mode: Mode,
    accounts: PassedAccounts<'a>,
    requested: Vec<Address>,
    section: Section,
    outputs: Vec<u8>,
    stated: StatedBytes<'a>,
}

/// The bytes that a simulation records and that the registry states back: the signing count, then
/// each value of [`Build::stated`] in the order that the build reads them.
enum StatedBytes<'a> {
    Found(Vec<u8>),
    Stated { bytes: &'a [u8], used: usize },
}

/// The accounts of the builder instruction after the implementation's: the implementation's
/// accounts again, the extra accounts, the signing accounts, then the last account. A result names
/// each address by its position in the builder instruction.
struct PassedAccounts<'a> {
    implementation_accounts: usize,
    /// Every account but the last one.
    named: &'a [AccountView],
    /// The accounts that earlier `MoreAccounts` rounds asked for.
    extra: &'a [AccountView],
}

impl PassedPositions for PassedAccounts<'_> {
    /// The rent payer's placeholder is the last account.
    fn position(&self, address: &Address) -> Option<u8> {
        let position = match *address == RENT_PAYER {
            true => self.named.len(),
            false => self.named.iter().position(|account| account.address() == address)?,
        };

        u8::try_from(self.implementation_accounts.checked_add(position)?).ok()
    }

    /// The last account is included.
    fn count(&self) -> usize {
        self.implementation_accounts.saturating_add(self.named.len()).saturating_add(1)
    }
}

impl PassedAccounts<'_> {
    /// The result account, once `program` owns it. The library allocates it on the first build.
    #[allow(clippy::disallowed_methods, reason = "the role of a passed account finds the result")]
    fn owned_result_account(
        &self,
        program: &Address,
        rent_payer: &Address,
    ) -> Result<Option<IndexedAccount>, BuildError> {
        let roles = self.named.iter().map(|view| PassedRole { address: view.address(), writable: view.is_writable() });
        let Some(slot) = result_account::find(roles, program, rent_payer) else {
            return Ok(None);
        };

        let view = *self.named.get(slot.position).ok_or(BuildError::WrongAccounts)?;
        let index = self.position(view.address()).ok_or(BuildError::TooLarge)?;
        let owned = result_account::claim(&view, slot, program, rent_payer)?;

        Ok(owned.then_some(IndexedAccount { view, index }))
    }
}

/// An account and its position in the builder instruction.
struct IndexedAccount {
    view: AccountView,
    index: u8,
}

enum Mode {
    /// Scratch is account `scratch_index` of the instruction, its last. It signs the call.
    Staged { scratch: AccountView, scratch_index: u8 },
    /// The rent payer is the last account.
    Executed { rent_payer: Address, program: Address },
}

impl<'a> Build<'a> {
    /// The build of an Anchor v2 handler. `bumps` is as in [`Build::new`].
    pub fn from_context<'c: 'a, T: TryAccounts>(ctx: &mut Context<'c, T>, bumps: &'a [u8]) -> Result<Self, BuildError> {
        Self::new(ctx.program_id, T::HEADER_SIZE, ctx.remaining_accounts(), bumps)
    }

    /// Reads the mode from the stack height. `implementation_accounts` is the number of accounts that the
    /// implementation names, which in Anchor v2 is `<T as TryAccounts>::HEADER_SIZE`. `accounts` are the ones
    /// after them: those accounts again, the extra accounts, the signing accounts, then scratch in staged
    /// mode or the rent payer in executed mode. `bumps`
    /// is the argument that the implementation passes as `{builder.bumps}`: the signing count, and under the
    /// registry also the choices that the simulation recorded.
    #[allow(clippy::disallowed_methods, reason = "the stack height says what the last account is")]
    pub fn new(
        program_id: &Address,
        implementation_accounts: usize,
        accounts: &'a [AccountView],
        bumps: &'a [u8],
    ) -> Result<Self, BuildError> {
        let (&signing_count, choices) = bumps.split_first().ok_or(BuildError::WrongBumps)?;
        let (last, named) = accounts.split_last().ok_or(BuildError::NoRentPayer)?;
        let last_index = implementation_accounts.checked_add(named.len()).ok_or(BuildError::TooLarge)?;
        let last_index = u8::try_from(last_index).map_err(|_| BuildError::TooLarge)?;

        let mode = match get_stack_height() == TRANSACTION_LEVEL_STACK_HEIGHT {
            // Scratch signs, because no caller can sign for a PDA. So a build cannot write over the
            // builder's own state.
            // allow-account-check: the accounts struct has no field for scratch
            true if !last.owned_by(program_id) || !last.is_writable() || !last.is_signer() => {
                return Err(BuildError::NoScratch)
            }
            true => Mode::Staged { scratch: *last, scratch_index: last_index },
            false => Mode::Executed { rent_payer: *last.address(), program: *program_id },
        };

        let passed = named.get(implementation_accounts..).ok_or(BuildError::WrongAccounts)?;
        let extra_count = passed.len().checked_sub(usize::from(signing_count)).ok_or(BuildError::WrongAccounts)?;
        let (extra, signing) = passed.split_at(extra_count);
        let accounts = PassedAccounts { implementation_accounts, named, extra };
        let signing = signing
            .iter()
            .filter_map(|account| accounts.position(account.address()))
            .map(PassedAccountIndex::new)
            .collect();

        let stated = match mode {
            Mode::Staged { .. } if !choices.is_empty() => return Err(BuildError::WrongBumps),
            Mode::Staged { .. } => StatedBytes::Found(alloc::vec![signing_count]),
            Mode::Executed { .. } => StatedBytes::Stated { bytes: choices, used: 0 },
        };

        Ok(Self { mode, accounts, requested: Vec::new(), section: Section::new(signing), outputs: Vec::new(), stated })
    }

    /// The program address of `seeds` under `program`, with the canonical bump.
    #[inline]
    pub fn program_address(&self, seeds: &[&[u8]], program: &Address) -> Result<Address, BuildError> {
        let address =
            intents_engine::find_program_address(seeds, &to_spec(program)).ok_or(BuildError::WrongAccounts)?;

        Ok(from_spec(address))
    }

    /// A choice that the build made from live state, such as which accounts of a range to name. A
    /// simulation records `live`. Under the registry it returns the stated value instead, so the
    /// executed build makes the same choice. The planner states it, and no signature covers it, so
    /// [`Stated`] names the use that keeps the text in control.
    pub fn stated<T: StatedValue>(&mut self, live: T) -> Result<Stated<T>, BuildError> {
        self.stated_value(live).map(Stated)
    }

    /// A stated value that the build also writes as the next output, which the signed text prints.
    /// The instruction then uses only the printed value. The outputs that come before it are already
    /// written.
    pub fn output_stated<T: StatedValue + AnchorSerialize>(&mut self, live: T) -> Result<T, BuildError> {
        let value = self.stated_value(live)?;
        serialize_into(&mut self.outputs, &value, BORSH_CONFIG).map_err(|_| BuildError::TooLarge)?;

        Ok(value)
    }

    fn stated_value<T: StatedValue>(&mut self, live: T) -> Result<T, BuildError> {
        match &mut self.stated {
            StatedBytes::Found(found) => {
                live.write(found);

                Ok(live)
            }
            StatedBytes::Stated { bytes, used } => {
                let end = used.checked_add(T::LEN).ok_or(BuildError::WrongBumps)?;
                let stated = bytes.get(*used..end).and_then(T::read);
                *used = end;

                stated.ok_or(BuildError::WrongBumps)
            }
        }
    }

    /// The accounts at `addresses`, in order, when an earlier round asked for them. When the caller
    /// did not pass them, the build records the request and stops with `Stop::Pending`, and
    /// `refusal::finish` asks for them with `MoreAccounts`. In executed mode that is an error.
    pub fn require_accounts<R>(&mut self, addresses: &[Address]) -> Result<&'a [AccountView], Stop<R>> {
        if addresses.is_empty() {
            return Ok(&[]);
        }

        let names = |window: &&[AccountView]| window.iter().map(AccountView::address).eq(addresses);

        match self.accounts.extra.windows(addresses.len()).find(names) {
            Some(given) => Ok(given),
            None if matches!(self.mode, Mode::Executed { .. }) => Err(BuildError::MissingAccounts.into()),
            None => {
                self.requested.extend_from_slice(addresses);

                Err(Stop::Pending(Requested(())))
            }
        }
    }

    /// [`Build::require_accounts`] for a fixed list, as an array that a caller destructures.
    pub fn require<const N: usize, R>(&mut self, addresses: &[Address; N]) -> Result<&'a [AccountView; N], Stop<R>> {
        let given = self.require_accounts(addresses)?;

        Ok(given.try_into().map_err(|_| BuildError::WrongAccounts)?)
    }

    /// The accounts that earlier rounds asked for, which the caller passed in this round.
    pub fn earlier_accounts(&self) -> &'a [AccountView] {
        self.accounts.extra
    }

    pub fn instruction(&mut self, program: &Address, accounts: &[Meta], data: &[u8]) -> Result<(), BuildError> {
        self.instruction_with_data(program, accounts, data.to_vec())
    }

    /// [`Build::instruction`] that keeps `data`, so long data costs no second copy. `accounts` can
    /// join several lists without a copy of them.
    pub fn instruction_with_data<M: Borrow<Meta>>(
        &mut self,
        program: &Address,
        accounts: impl IntoIterator<Item = M>,
        data: Vec<u8>,
    ) -> Result<(), BuildError> {
        if !self.requested.is_empty() {
            return Err(BuildError::AfterRequest);
        }

        self.section.push(&self.accounts, program, accounts, data)
    }

    /// Writes `outputs` in borsh. The fields of the type are the interface's outputs, in its order.
    pub fn outputs<T: Outputs>(&mut self, outputs: &T) -> Result<(), BuildError> {
        let len = serialized_size(outputs, BORSH_CONFIG).map_err(|_| BuildError::TooLarge)?;
        self.outputs.reserve_exact(usize::try_from(len).map_err(|_| BuildError::TooLarge)?);

        serialize_into(&mut self.outputs, outputs, BORSH_CONFIG).map_err(|_| BuildError::TooLarge)
    }

    /// Adds borsh bytes to the outputs. [`Build::outputs`] writes them from a type, which holds their
    /// order.
    pub fn output(&mut self, bytes: &[u8]) {
        self.outputs.extend_from_slice(bytes);
    }

    /// Adds a `bytes` or a `string` output in borsh: a `u32` length, then the bytes.
    pub fn output_bytes(&mut self, bytes: &[u8]) -> Result<(), BuildError> {
        let len = u32::try_from(bytes.len()).map_err(|_| BuildError::TooLarge)?;
        self.outputs.extend_from_slice(&len.to_le_bytes());
        self.outputs.extend_from_slice(bytes);

        Ok(())
    }

    /// Starts an array output in borsh with its `u32` count. Each item follows with `output`, or with
    /// `output_bytes` for a `string` or `bytes` item.
    pub fn output_count(&mut self, count: usize) -> Result<(), BuildError> {
        let count = u32::try_from(count).map_err(|_| BuildError::TooLarge)?;
        self.outputs.extend_from_slice(&count.to_le_bytes());

        Ok(())
    }

    /// Writes `MoreAccounts` when the builder asked for accounts, and the instructions otherwise.
    pub fn finish(self) -> Result<(), BuildError> {
        let stated = match &self.stated {
            StatedBytes::Found(found) => found.as_slice(),
            StatedBytes::Stated { bytes, used } if *used == bytes.len() => bytes,
            StatedBytes::Stated { .. } => return Err(BuildError::WrongBumps),
        };
        let built = Written::Built { section: &self.section, outputs: &self.outputs, stated };

        match self.mode {
            Mode::Staged { scratch, scratch_index } if self.requested.is_empty() => {
                write_pointed(scratch, scratch_index, &built)
            }
            Mode::Staged { scratch, scratch_index } => {
                write_pointed(scratch, scratch_index, &Written::MoreAccounts(&self.requested))
            }
            Mode::Executed { rent_payer, program } => {
                match self.accounts.owned_result_account(&program, &rent_payer)? {
                    Some(account) => write_pointed(account.view, account.index, &built),
                    None => write_returned(&built),
                }
            }
        }
    }

    /// A precondition that does not hold, such as `vaultPaused`. In executed mode it fails the
    /// instruction, because the state changed since the simulation.
    pub fn refuse(self, code: &str, message: &str) -> Result<(), BuildError> {
        match self.mode {
            Mode::Staged { scratch, scratch_index } => {
                write_pointed(scratch, scratch_index, &Written::Refused { code, message, run_first: &[] })
            }
            Mode::Executed { .. } => Err(BuildError::Refused),
        }
    }

    /// [`Build::refuse`] that names the action that the person runs first, after which the build
    /// can succeed.
    pub fn refuse_running_first(self, code: &str, message: &str, action: &RunFirst<'_>) -> Result<(), BuildError> {
        match self.mode {
            Mode::Staged { scratch, scratch_index } => {
                let run_first = action.bytes()?;

                write_pointed(scratch, scratch_index, &Written::Refused { code, message, run_first: &run_first })
            }
            Mode::Executed { .. } => Err(BuildError::Refused),
        }
    }
}

/// Writes `result` into scratch or the result account, and a `ResultPointerV1` to it in return data.
#[allow(clippy::disallowed_methods, reason = "the builder writes its result into an account that no struct names")]
fn write_pointed(mut account: AccountView, account_index: u8, result: &Written<'_>) -> Result<(), BuildError> {
    let mut data = account.try_borrow_mut().map_err(|_| BuildError::ScratchBorrowed)?;
    let len = result.write(&mut data)?;
    drop(data);

    set_return_data(bytes_of(&layout::pointer(result.kind(), account_index, len)?));

    Ok(())
}

/// Writes `result` in return data. The buffer sits in this frame, so the result costs no heap.
#[inline(never)]
fn write_returned(result: &Written<'_>) -> Result<(), BuildError> {
    let mut buffer = [0; MAX_RETURN_DATA];
    let len = result.write(&mut buffer)?;
    set_return_data(buffer.get(..len).ok_or(BuildError::TooLarge)?);

    Ok(())
}

/// A value that the planner states and that no signature covers. Its one accessor names the use
/// that keeps the signed text in control. [`Build::output_stated`] covers the other use, a value that
/// the text prints.
#[must_use]
pub struct Stated<T>(T);

impl<T> Stated<T> {
    /// For a choice that the builder checks against live state, or that another program checks,
    /// such as an idempotent create.
    pub fn checked_elsewhere(self) -> T {
        self.0
    }
}

mod sealed {
    pub trait Sealed {}
}

/// A type that the build can state. Each one reads only its own encoding, so a stated `bool` is
/// `0` or `1`.
pub trait StatedValue: sealed::Sealed + Copy {
    const LEN: usize;

    fn write(self, bytes: &mut Vec<u8>);

    /// `None` unless `bytes` is `LEN` bytes of a value.
    fn read(bytes: &[u8]) -> Option<Self>;
}

impl sealed::Sealed for bool {}

impl StatedValue for bool {
    const LEN: usize = 1;

    fn write(self, bytes: &mut Vec<u8>) {
        bytes.push(u8::from(self));
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0] => Some(false),
            [1] => Some(true),
            _ => None,
        }
    }
}

impl<const N: usize> sealed::Sealed for [bool; N] {}

impl<const N: usize> StatedValue for [bool; N] {
    const LEN: usize = N;

    fn write(self, bytes: &mut Vec<u8>) {
        self.into_iter().for_each(|value| value.write(bytes));
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; N] = bytes.try_into().ok()?;
        let mut values = [false; N];

        for (value, byte) in values.iter_mut().zip(bytes) {
            *value = bool::read(&[*byte])?;
        }

        Some(values)
    }
}

macro_rules! stated_integer {
    ($($integer:ty),*) => {$(
        impl sealed::Sealed for $integer {}

        impl StatedValue for $integer {
            const LEN: usize = core::mem::size_of::<$integer>();

            fn write(self, bytes: &mut Vec<u8>) {
                bytes.extend_from_slice(&self.to_le_bytes());
            }

            fn read(bytes: &[u8]) -> Option<Self> {
                bytes.try_into().ok().map(<$integer>::from_le_bytes)
            }
        }
    )*};
}

stated_integer!(i32, u64, u128);

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: StatedValue + PartialEq + core::fmt::Debug>(value: T) {
        let mut bytes = Vec::new();
        value.write(&mut bytes);

        assert_eq!(bytes.len(), T::LEN);
        assert_eq!(T::read(&bytes), Some(value));
    }

    #[test]
    fn each_stated_value_round_trips() {
        round_trip(true);
        round_trip(false);
        round_trip([true, false]);
        round_trip(-7_i32);
        round_trip(u64::MAX);
        round_trip(u128::MAX);
    }

    #[test]
    fn a_stated_bool_is_zero_or_one() {
        assert_eq!(bool::read(&[2]), None);
        assert_eq!(<[bool; 2]>::read(&[1, 2]), None);
        assert_eq!(<[bool; 2]>::read(&[1]), None);
        assert_eq!(u64::read(&[0; 7]), None);
    }
}
