use alloc::vec::Vec;

use bytemuck::bytes_of;
use intents_spec::builder::ResultKind;
use pinocchio::account::AccountView;
use pinocchio::address::Address;
use pinocchio::cpi::set_return_data;
use solana_instruction::syscalls::get_stack_height;

use crate::layout::{self, Section};
use crate::meta::RENT_PAYER;
use crate::refusal::Stop;
use crate::{BuildError, Meta};

/// The stack height of a top-level instruction. A builder runs there only in a simulation.
const TRANSACTION_LEVEL_STACK_HEIGHT: usize = 1;

/// The result of one builder instruction, as the handler adds to it.
pub struct Build<'a> {
    mode: Mode,
    /// The accounts that earlier `MoreAccounts` rounds asked for, after the implementation's accounts.
    extra_accounts: &'a [AccountView],
    returned: usize,
    requested: Vec<Address>,
    section: Section,
    outputs: Vec<u8>,
    bumps: StatedBytes<'a>,
}

/// The bumps of the builder's program addresses. A simulation finds each canonical bump and
/// returns it in the result. `begin_intent` states the bumps back, so each address derives with
/// one hash, and a bump that is missing, not canonical, or not used fails the builder.
/// The bytes that a simulation records and that `begin_intent` states back, in the order that the
/// build reads them: each program address's bump, and each value of [`Build::stated`].
enum StatedBytes<'a> {
    Found(Vec<u8>),
    Stated { bytes: &'a [u8], used: usize },
}

enum Mode {
    /// Scratch is account `scratch_index` of the instruction, its last.
    Staged { scratch: AccountView, scratch_index: u8 },
    /// The rent payer is the last account. The hash covers its address in place of the placeholder,
    /// so the caller compares real addresses and never maps one back.
    Hashed { rent_payer: Address },
}

impl<'a> Build<'a> {
    /// Reads the mode from the stack height. `implementation_accounts` is the number of accounts that the
    /// implementation names, which in Anchor v2 is `<T as TryAccounts>::HEADER_SIZE`. `accounts` are the ones
    /// after them: the extra accounts, then scratch in staged mode or the rent payer in hashed mode. `bumps`
    /// is the argument that the implementation passes as `{builder.bumps}`: empty in a simulation, and the
    /// bumps that the simulation found under `begin_intent`.
    pub fn new(
        program_id: &Address,
        implementation_accounts: usize,
        accounts: &'a [AccountView],
        bumps: &'a [u8],
    ) -> Result<Self, BuildError> {
        let (&signing_count, stated_bumps) = bumps.split_first().ok_or(BuildError::WrongBumps)?;
        let (mode, passed) = if get_stack_height() == TRANSACTION_LEVEL_STACK_HEIGHT {
            let (scratch, passed) = accounts.split_last().ok_or(BuildError::NoScratch)?;

            if !scratch.owned_by(program_id) || !scratch.is_writable() {
                return Err(BuildError::NoScratch);
            }

            let scratch_index = implementation_accounts.checked_add(passed.len()).ok_or(BuildError::TooLarge)?;
            let scratch_index = u8::try_from(scratch_index).map_err(|_| BuildError::TooLarge)?;

            (Mode::Staged { scratch: *scratch, scratch_index }, passed)
        } else {
            let (rent_payer, passed) = accounts.split_last().ok_or(BuildError::NoRentPayer)?;

            (Mode::Hashed { rent_payer: *rent_payer.address() }, passed)
        };

        let extra_count = passed.len().checked_sub(usize::from(signing_count)).ok_or(BuildError::WrongAccounts)?;
        let (extra_accounts, signing) = passed.split_at(extra_count);
        let signing = signing.iter().map(|account| *account.address()).collect();

        let rent_payer = match mode {
            Mode::Staged { .. } => RENT_PAYER,
            Mode::Hashed { rent_payer } => rent_payer,
        };

        let bumps = match mode {
            Mode::Staged { .. } if !stated_bumps.is_empty() => return Err(BuildError::WrongBumps),
            Mode::Staged { .. } => StatedBytes::Found(alloc::vec![signing_count]),
            Mode::Hashed { .. } => StatedBytes::Stated { bytes: stated_bumps, used: 0 },
        };

        Ok(Self {
            mode,
            extra_accounts,
            returned: 0,
            requested: Vec::new(),
            section: Section::new(rent_payer, signing),
            outputs: Vec::new(),
            bumps,
        })
    }

    /// The program address of `seeds` under `program`. A simulation searches for the canonical
    /// bump. Under `begin_intent` the next stated bump derives it with one hash, and fails unless
    /// it is canonical.
    pub fn program_address(&mut self, seeds: &[&[u8]], program: &Address) -> Result<Address, BuildError> {
        match &mut self.bumps {
            StatedBytes::Found(found) => {
                let (address, bump) =
                    Address::try_find_program_address(seeds, program).ok_or(BuildError::WrongAccounts)?;
                found.push(bump);

                Ok(address)
            }
            StatedBytes::Stated { bytes, used } => {
                let bump = *bytes.get(*used).ok_or(BuildError::WrongBumps)?;
                let program = intents_spec::Address(program.to_bytes());
                let address = intents_engine::program_address(seeds, bump, &program).ok_or(BuildError::WrongBumps)?;
                *used = used.saturating_add(1);

                Ok(Address::new_from_array(address.0))
            }
        }
    }

    /// A choice that the build made from live state, such as which accounts of a range to name. A
    /// simulation records `chosen` with the bumps. Under `begin_intent` it returns the stated bytes
    /// instead, so the hashed build makes the same choice. The planner states them, so the builder
    /// checks them against live state, and uses them only for a choice that another program checks.
    pub fn stated<const N: usize>(&mut self, chosen: [u8; N]) -> Result<[u8; N], BuildError> {
        match &mut self.bumps {
            StatedBytes::Found(found) => {
                found.extend_from_slice(&chosen);

                Ok(chosen)
            }
            StatedBytes::Stated { bytes, used } => {
                let end = used.checked_add(N).ok_or(BuildError::WrongBumps)?;
                let stated = bytes.get(*used..end).and_then(|stated| stated.try_into().ok());
                *used = end;

                stated.ok_or(BuildError::WrongBumps)
            }
        }
    }

    /// The accounts at `addresses`, in order, when the caller passed them after the ones that earlier
    /// calls returned. When the caller did not pass them, the build records the request and stops
    /// with `Stop::Pending`, and `refusal::finish` asks for them with `MoreAccounts`. In hashed mode
    /// that is an error.
    pub fn require_accounts<R>(&mut self, addresses: &[Address]) -> Result<&'a [AccountView], Stop<R>> {
        let rest = self.extra_accounts.get(self.returned..).unwrap_or_default();

        if addresses.is_empty() {
            return Ok(&[]);
        }

        if rest.is_empty() {
            if matches!(self.mode, Mode::Hashed { .. }) {
                return Err(BuildError::MissingAccounts.into());
            }

            self.requested.extend_from_slice(addresses);
            return Err(Stop::Pending);
        }

        let given = rest.get(..addresses.len()).ok_or(BuildError::WrongAccounts)?;

        if given.iter().zip(addresses).any(|(account, address)| account.address() != address) {
            return Err(BuildError::WrongAccounts.into());
        }

        self.returned = self.returned.saturating_add(addresses.len());

        Ok(given)
    }

    /// The accounts that earlier rounds asked for, which the caller passed in this round.
    pub fn earlier_accounts(&self) -> &'a [AccountView] {
        self.extra_accounts
    }

    pub fn instruction(&mut self, program: &Address, accounts: &[Meta], data: &[u8]) -> Result<(), BuildError> {
        if !self.requested.is_empty() {
            return Err(BuildError::AfterRequest);
        }

        self.section.push(program, accounts, data)
    }

    /// Adds to the interface's outputs, which the builder writes in order, in borsh.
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
        let found = match &self.bumps {
            StatedBytes::Found(found) => found.as_slice(),
            StatedBytes::Stated { bytes, used } if *used == bytes.len() => &[],
            StatedBytes::Stated { .. } => return Err(BuildError::WrongBumps),
        };

        match self.mode {
            Mode::Staged { scratch, scratch_index } if self.requested.is_empty() => {
                let ready = layout::ready(&self.section, &self.outputs, found)?;

                write_staged(scratch, scratch_index, ResultKind::Ready, &ready)
            }
            Mode::Staged { scratch, scratch_index } => {
                write_staged(scratch, scratch_index, ResultKind::MoreAccounts, &layout::more_accounts(&self.requested)?)
            }
            Mode::Hashed { .. } => {
                set_return_data(&layout::hashed(&self.section, &self.outputs)?);
                Ok(())
            }
        }
    }

    /// A precondition that does not hold, such as `vaultPaused`. In hashed mode it fails the
    /// instruction, because the state changed since the simulation.
    pub fn refuse(self, code: &str, message: &str) -> Result<(), BuildError> {
        match self.mode {
            Mode::Staged { scratch, scratch_index } => {
                write_staged(scratch, scratch_index, ResultKind::Refused, &layout::refused(code, message)?)
            }
            Mode::Hashed { .. } => Err(BuildError::Refused),
        }
    }
}

fn write_staged(
    mut scratch: AccountView,
    scratch_index: u8,
    kind: ResultKind,
    result: &[u8],
) -> Result<(), BuildError> {
    let pointer = layout::pointer(kind, scratch_index, result.len())?;
    let mut data = scratch.try_borrow_mut().map_err(|_| BuildError::ScratchBorrowed)?;
    data.get_mut(..result.len()).ok_or(BuildError::TooLarge)?.copy_from_slice(result);
    drop(data);

    set_return_data(bytes_of(&pointer));

    Ok(())
}
