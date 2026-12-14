use pinocchio::cpi::{Seed, Signer};
use pinocchio::{error::ProgramError, AccountView, Address, ProgramResult};
use pinocchio_system::create_account_with_minimum_balance_signed;
use sdp_intents_spec::loader::{program_data_authority, LOADER};

use crate::error::VectorTextError;

const SEED: &[u8] = b"pause";
const VERSION: u8 = 1;
const SPACE: usize = 66;
const LOADER_ID: Address = Address::new_from_array(LOADER.0);

struct Pause<'a> {
    paused: bool,
    authority: &'a [u8; 32],
    admin: &'a [u8; 32],
}

impl<'a> Pause<'a> {
    fn read(data: &'a [u8]) -> Result<Self, ProgramError> {
        let [VERSION, paused @ (0 | 1), keys @ ..] = data else {
            return Err(ProgramError::InvalidAccountData);
        };
        let Keys { authority, admin } = read_keys(keys)?;

        Ok(Self { paused: *paused == 1, authority, admin })
    }
}

pub fn require_running(program: &Address, pause: &AccountView) -> ProgramResult {
    check_pda(program, pause)?;
    let data = pause.try_borrow()?;

    match Pause::read(&data)?.paused {
        true => Err(VectorTextError::Paused.into()),
        false => Ok(()),
    }
}

pub fn process(program: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    match (data, accounts) {
        ([0x80, keys @ ..], [payer, authority, program_data, pause, system]) => {
            initialize(program, [payer, authority, program_data, pause, system], keys)
        }
        ([0x81], [pause, signer]) => change(program, pause, signer, PauseChange::Paused(true)),
        ([0x82], [pause, signer]) => change(program, pause, signer, PauseChange::Paused(false)),
        ([0x83, next @ ..], [pause, signer]) => change(program, pause, signer, PauseChange::Authority(next)),
        ([0x84, next @ ..], [pause, signer, program_data]) => {
            check_upgrade_authority(program, signer, program_data)?;
            check_pda(program, pause)?;
            let mut data = pause.try_borrow_mut()?;
            Pause::read(&data)?;
            fields(&mut data)?.admin.copy_from_slice(key(next)?);

            Ok(())
        }
        _ => Err(ProgramError::InvalidInstructionData),
    }
}

fn initialize(program: &Address, accounts: [&mut AccountView; 5], keys: &[u8]) -> ProgramResult {
    let [payer, authority, program_data, pause, system] = accounts;
    let keys = read_keys(keys)?;
    check_upgrade_authority(program, authority, program_data)?;
    let (address, bump) = Address::find_program_address(&[SEED], program);

    if !payer.is_signer() || pause.address() != &address || system.address() != &pinocchio_system::ID {
        return Err(ProgramError::InvalidArgument);
    }

    if pause.owned_by(program) {
        return Err(ProgramError::AccountAlreadyInitialized);
    }

    let bump = [bump];
    let seeds = [Seed::from(SEED), Seed::from(&bump)];
    create_account_with_minimum_balance_signed(pause, SPACE, program, payer, None, &[Signer::from(&seeds)])?;
    let mut data = pause.try_borrow_mut()?;
    let state = fields(&mut data)?;
    *state.version = VERSION;
    *state.paused = 0;
    state.authority.copy_from_slice(keys.authority);
    state.admin.copy_from_slice(keys.admin);

    Ok(())
}

enum PauseChange<'a> {
    Paused(bool),
    Authority(&'a [u8]),
}

fn change(program: &Address, pause: &mut AccountView, signer: &AccountView, change: PauseChange<'_>) -> ProgramResult {
    check_pda(program, pause)?;
    let mut data = pause.try_borrow_mut()?;
    let state = Pause::read(&data)?;
    let expected = match change {
        PauseChange::Paused(_) => state.authority,
        PauseChange::Authority(_) => state.admin,
    };
    check_signer(signer, expected)?;
    let state = fields(&mut data)?;

    match change {
        PauseChange::Paused(next) => *state.paused = u8::from(next),
        PauseChange::Authority(next) => state.authority.copy_from_slice(key(next)?),
    }

    Ok(())
}

fn check_pda(program: &Address, pause: &AccountView) -> ProgramResult {
    if !pause.owned_by(program) || pause.address() != &Address::find_program_address(&[SEED], program).0 {
        return Err(ProgramError::InvalidAccountData);
    }

    Ok(())
}

fn check_upgrade_authority(program: &Address, signer: &AccountView, program_data: &AccountView) -> ProgramResult {
    if !program_data.owned_by(&LOADER_ID)
        || program_data.address() != &Address::find_program_address(&[program.as_ref()], &LOADER_ID).0
    {
        return Err(ProgramError::InvalidAccountData);
    }

    let data = program_data.try_borrow()?;
    let authority = program_data_authority(&data).ok_or(ProgramError::InvalidAccountData)?;

    check_signer(signer, authority)
}

fn check_signer(signer: &AccountView, expected: &[u8; 32]) -> ProgramResult {
    if !signer.is_signer() || signer.address().as_array() != expected {
        return Err(ProgramError::MissingRequiredSignature);
    }

    Ok(())
}

struct Keys<'a> {
    authority: &'a [u8; 32],
    admin: &'a [u8; 32],
}

fn read_keys(bytes: &[u8]) -> Result<Keys<'_>, ProgramError> {
    let (authority, admin) = bytes.split_first_chunk::<32>().ok_or(ProgramError::InvalidInstructionData)?;

    Ok(Keys { authority: key(authority)?, admin: key(admin)? })
}

fn key(bytes: &[u8]) -> Result<&[u8; 32], ProgramError> {
    let key = bytes.try_into().map_err(|_| ProgramError::InvalidInstructionData)?;

    if key == &[0; 32] {
        return Err(ProgramError::InvalidArgument);
    }

    Ok(key)
}

struct Fields<'a> {
    version: &'a mut u8,
    paused: &'a mut u8,
    authority: &'a mut [u8; 32],
    admin: &'a mut [u8; 32],
}

fn fields(data: &mut [u8]) -> Result<Fields<'_>, ProgramError> {
    let Some(([version, paused], keys)) = data.split_first_chunk_mut::<2>() else {
        return Err(ProgramError::InvalidAccountData);
    };
    let (keys, []) = keys.as_chunks_mut::<32>() else {
        return Err(ProgramError::InvalidAccountData);
    };
    let [authority, admin] = keys else {
        return Err(ProgramError::InvalidAccountData);
    };

    Ok(Fields { version, paused, authority, admin })
}
