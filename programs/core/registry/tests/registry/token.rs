//! SPL Token and Token-2022 accounts in LiteSVM, written in the layouts of the token programs.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use solana_account::Account;

use crate::svm::{failure, Failure};

pub const TOKEN_PROGRAM: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const TOKEN_2022_PROGRAM: Address = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const ASSOCIATED_TOKEN_PROGRAM: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const INITIALIZED: u8 = 1;
/// Token-2022's account type of a token account, then an `ImmutableOwner` entry of no bytes.
const IMMUTABLE_OWNER_ACCOUNT: [u8; 5] = [2, 7, 0, 0, 0];

pub fn associated_token_account(owner: &Address, mint: &Address) -> Address {
    associated_account_of(&TOKEN_PROGRAM, owner, mint)
}

pub fn associated_token_2022_account(owner: &Address, mint: &Address) -> Address {
    associated_account_of(&TOKEN_2022_PROGRAM, owner, mint)
}

fn associated_account_of(program: &Address, owner: &Address, mint: &Address) -> Address {
    Address::find_program_address(&[owner.as_ref(), program.as_ref(), mint.as_ref()], &ASSOCIATED_TOKEN_PROGRAM).0
}

/// A mint of 82 bytes with no authorities and `decimals` at byte 44.
pub fn set_mint(svm: &mut LiteSVM, mint: &Address, decimals: u8) -> Result<(), Failure> {
    set_token_program_account(svm, mint, TOKEN_PROGRAM, &mint_data(decimals))
}

/// A Token-2022 mint of 82 bytes, with no extensions, in the layout of [`set_mint`].
pub fn set_token_2022_mint(svm: &mut LiteSVM, mint: &Address, decimals: u8) -> Result<(), Failure> {
    set_token_program_account(svm, mint, TOKEN_2022_PROGRAM, &mint_data(decimals))
}

fn mint_data(decimals: u8) -> Vec<u8> {
    [&[0u8; 44][..], &[decimals, INITIALIZED], &[0; 36]].concat()
}

/// An initialized token account of `owner` for `mint` that holds `amount`: the mint, the owner,
/// the amount, no delegate, the state, then no native amount, delegated amount, or close
/// authority. It is 165 bytes.
pub fn set_token_account(
    svm: &mut LiteSVM,
    address: &Address,
    mint: &Address,
    owner: &Address,
    amount: u64,
) -> Result<(), Failure> {
    set_token_program_account(svm, address, TOKEN_PROGRAM, &token_account_data(mint, owner, amount))
}

/// A Token-2022 account in the layout of [`set_token_account`], then its account type and the
/// immutable owner extension of an associated token account. It is 170 bytes.
pub fn set_token_2022_account(
    svm: &mut LiteSVM,
    address: &Address,
    mint: &Address,
    owner: &Address,
    amount: u64,
) -> Result<(), Failure> {
    let data = [token_account_data(mint, owner, amount), IMMUTABLE_OWNER_ACCOUNT.to_vec()].concat();

    set_token_program_account(svm, address, TOKEN_2022_PROGRAM, &data)
}

fn token_account_data(mint: &Address, owner: &Address, amount: u64) -> Vec<u8> {
    let no_delegate = [0u8; 36];
    let after_state = [0u8; 12 + 8 + 36];

    [mint.as_ref(), owner.as_ref(), &amount.to_le_bytes(), &no_delegate, &[INITIALIZED], &after_state].concat()
}

pub fn token_amount(svm: &LiteSVM, address: &Address) -> Option<u64> {
    let data = svm.get_account(address)?.data;

    data.get(64..72)?.try_into().ok().map(u64::from_le_bytes)
}

fn set_token_program_account(
    svm: &mut LiteSVM,
    address: &Address,
    program: Address,
    data: &[u8],
) -> Result<(), Failure> {
    let account = Account {
        lamports: svm.minimum_balance_for_rent_exemption(data.len()),
        data: data.to_vec(),
        owner: program,
        executable: false,
        rent_epoch: 0,
    };

    svm.set_account(*address, account).map_err(|error| failure(format!("{error:?}")))
}
