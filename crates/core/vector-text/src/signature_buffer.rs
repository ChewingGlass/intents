use pinocchio::account::Ref;
use pinocchio::cpi::{Seed, Signer};
use pinocchio::{error::ProgramError, AccountView, Address, ProgramResult};
use pinocchio_system::create_account_with_minimum_balance_signed;

const SEED: &[u8] = b"signature";

pub fn process(program: &Address, size: usize, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    match (data, accounts) {
        ([0x85], [writer, buffer, system]) => initialize(program, size, writer, buffer, system),
        ([0x86, lo, hi, part @ ..], [writer, buffer]) => {
            check_writer(program, writer, buffer)?;
            let start = usize::from(u16::from_le_bytes([*lo, *hi]));
            let end = start.checked_add(part.len()).ok_or(ProgramError::ArithmeticOverflow)?;
            let mut data = buffer.try_borrow_mut()?;

            if data.len() != size {
                return Err(ProgramError::InvalidAccountData);
            }

            data.get_mut(start..end).ok_or(ProgramError::InvalidInstructionData)?.copy_from_slice(part);

            Ok(())
        }
        ([0x87], [writer, buffer]) => close(program, writer, buffer),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}

pub fn signature<'a>(program: &Address, view: &'a AccountView, size: usize) -> Result<Ref<'a, [u8]>, ProgramError> {
    if !view.owned_by(program) || view.data_len() != size {
        return Err(ProgramError::InvalidAccountData);
    }

    view.try_borrow()
}

fn initialize(
    program: &Address,
    size: usize,
    writer: &AccountView,
    buffer: &mut AccountView,
    system: &AccountView,
) -> ProgramResult {
    let (address, bump) = Address::find_program_address(&[SEED, writer.address().as_ref()], program);

    if buffer.address() != &address || !writer.is_signer() || system.address() != &pinocchio_system::ID {
        return Err(ProgramError::InvalidArgument);
    }

    if buffer.owned_by(program) {
        return Err(ProgramError::AccountAlreadyInitialized);
    }

    let bump = [bump];
    let seeds = [Seed::from(SEED), Seed::from(writer.address().as_ref()), Seed::from(&bump)];

    create_account_with_minimum_balance_signed(buffer, size, program, writer, None, &[Signer::from(&seeds)])
}

fn close(program: &Address, writer: &mut AccountView, buffer: &mut AccountView) -> ProgramResult {
    check_writer(program, writer, buffer)?;
    let refund = writer.lamports().checked_add(buffer.lamports()).ok_or(ProgramError::ArithmeticOverflow)?;
    writer.set_lamports(refund);

    buffer.close()
}

fn check_writer(program: &Address, writer: &AccountView, buffer: &AccountView) -> ProgramResult {
    let (address, _) = Address::find_program_address(&[SEED, writer.address().as_ref()], program);

    if !writer.is_signer() || !buffer.owned_by(program) || buffer.address() != &address {
        return Err(ProgramError::InvalidArgument);
    }

    Ok(())
}
