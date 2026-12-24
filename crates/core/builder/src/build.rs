use alloc::vec::Vec;

use anchor_lang::{Context, TryAccounts};
use bytemuck::bytes_of;
use intents_spec::builder::ResultKind;
use pinocchio::account::AccountView;
use pinocchio::address::Address;
use pinocchio::cpi::{set_return_data, MAX_RETURN_DATA};
use solana_instruction::syscalls::get_stack_height;

use crate::layout::{self, Section};
use crate::meta::RENT_PAYER;
use crate::refusal::{Requested, Stop};
use crate::result_account::{self, PassedRole};
use crate::{BuildError, Meta};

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

impl PassedAccounts<'_> {
    /// The position of `address` in the builder instruction. The rent payer's placeholder is the
    /// last account.
    fn index(&self, address: &Address) -> Option<u8> {
        let position = match *address == RENT_PAYER {
            true => self.named.len(),
            false => self.named.iter().position(|account| account.address() == address)?,
        };

        u8::try_from(self.implementation_accounts.checked_add(position)?).ok()
    }

    /// The count of the builder instruction's accounts, the last one included.
    fn count(&self) -> usize {
        self.implementation_accounts.saturating_add(self.named.len()).saturating_add(1)
    }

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
        let index = self.index(view.address()).ok_or(BuildError::TooLarge)?;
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
        let signing = signing.iter().map(|account| *account.address()).collect();

        let stated = match mode {
            Mode::Staged { .. } if !choices.is_empty() => return Err(BuildError::WrongBumps),
            Mode::Staged { .. } => StatedBytes::Found(alloc::vec![signing_count]),
            Mode::Executed { .. } => StatedBytes::Stated { bytes: choices, used: 0 },
        };

        Ok(Self {
            mode,
            accounts: PassedAccounts { implementation_accounts, named, extra },
            requested: Vec::new(),
            section: Section::new(signing),
            outputs: Vec::new(),
            stated,
        })
    }

    /// The program address of `seeds` under `program`, with the canonical bump.
    pub fn program_address(&self, seeds: &[&[u8]], program: &Address) -> Result<Address, BuildError> {
        let program = intents_spec::Address(program.to_bytes());
        let address = intents_engine::find_program_address(seeds, &program).ok_or(BuildError::WrongAccounts)?;

        Ok(Address::new_from_array(address.0))
    }

    /// A choice that the build made from live state, such as which accounts of a range to name. A
    /// simulation records `chosen`. Under the registry it returns the stated bytes
    /// instead, so the executed build makes the same choice. The planner states them, and no
    /// signature covers them, so [`Stated`] names the two uses that keep the text in control.
    pub fn stated<const N: usize>(&mut self, chosen: [u8; N]) -> Result<Stated<N>, BuildError> {
        match &mut self.stated {
            StatedBytes::Found(found) => {
                found.extend_from_slice(&chosen);

                Ok(Stated(chosen))
            }
            StatedBytes::Stated { bytes, used } => {
                let end = used.checked_add(N).ok_or(BuildError::WrongBumps)?;
                let stated = bytes.get(*used..end).and_then(|stated| stated.try_into().ok());
                *used = end;

                stated.map(Stated).ok_or(BuildError::WrongBumps)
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
        let stated = match &self.stated {
            StatedBytes::Found(found) => found.as_slice(),
            StatedBytes::Stated { bytes, used } if *used == bytes.len() => bytes,
            StatedBytes::Stated { .. } => return Err(BuildError::WrongBumps),
        };
        let account_count = self.accounts.count();
        let built = || {
            layout::built(&self.section, &self.outputs, stated, |address| self.accounts.index(address), account_count)
        };

        match self.mode {
            Mode::Staged { scratch, scratch_index } if self.requested.is_empty() => {
                write_pointed(scratch, scratch_index, ResultKind::Built, &built()?)
            }
            Mode::Staged { scratch, scratch_index } => write_pointed(
                scratch,
                scratch_index,
                ResultKind::MoreAccounts,
                &layout::more_accounts(&self.requested)?,
            ),
            Mode::Executed { rent_payer, program } => {
                let result = built()?;

                if let Some(account) = self.accounts.owned_result_account(&program, &rent_payer)? {
                    return write_pointed(account.view, account.index, ResultKind::Built, &result);
                }

                if result.len() > MAX_RETURN_DATA {
                    return Err(BuildError::TooLarge);
                }

                set_return_data(&result);

                Ok(())
            }
        }
    }

    /// A precondition that does not hold, such as `vaultPaused`. In executed mode it fails the
    /// instruction, because the state changed since the simulation.
    pub fn refuse(self, code: &str, message: &str) -> Result<(), BuildError> {
        match self.mode {
            Mode::Staged { scratch, scratch_index } => {
                write_pointed(scratch, scratch_index, ResultKind::Refused, &layout::refused(code, message)?)
            }
            Mode::Executed { .. } => Err(BuildError::Refused),
        }
    }
}

/// Writes `result` into scratch or the result account, and a `ResultPointerV1` to it in return data.
#[allow(clippy::disallowed_methods, reason = "the builder writes its result into an account that no struct names")]
fn write_pointed(
    mut account: AccountView,
    account_index: u8,
    kind: ResultKind,
    result: &[u8],
) -> Result<(), BuildError> {
    let pointer = layout::pointer(kind, account_index, result.len())?;
    let mut data = account.try_borrow_mut().map_err(|_| BuildError::ScratchBorrowed)?;
    data.get_mut(..result.len()).ok_or(BuildError::TooLarge)?.copy_from_slice(result);
    drop(data);

    set_return_data(bytes_of(&pointer));

    Ok(())
}

/// Bytes that the planner states and that no signature covers. Each accessor names a use that
/// keeps the signed text in control of the transaction.
#[must_use]
pub struct Stated<const N: usize>([u8; N]);

impl<const N: usize> Stated<N> {
    /// For a choice that the builder checks against live state, or that another program checks,
    /// such as an idempotent create.
    pub fn checked_elsewhere(self) -> [u8; N] {
        self.0
    }

    /// For a value that the builder returns as an output, which the signed text prints. The
    /// instruction uses only the printed value, never these bytes.
    pub fn to_print(self) -> [u8; N] {
        self.0
    }
}
