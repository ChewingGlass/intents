//! The token instructions that builders add most, for SPL Token and Token-2022. Both programs use
//! the same layout for these instructions and for the base of a mint and a token account.

use intents_engine::token::{TokenAccount as TokenState, TokenIdentity, AMOUNT, MINT, OWNER};
use intents_spec::values::mint::{mint_decimals, MintAccount};
use pinocchio::account::{AccountView, Ref};
use pinocchio::address::Address;
use pinocchio::error::ProgramError;

use crate::account::{is_uninitialized, AccountKind, Loaded, Slot};
use crate::layout::spec_address;
use crate::programs::{ASSOCIATED_TOKEN, SYSTEM, TOKEN, TOKEN_2022};
use crate::{Build, BuildError, Meta};

const CREATE_IDEMPOTENT: u8 = 1;
const TRANSFER_CHECKED: u8 = 12;

/// The seeds of the associated token account of `owner` for `mint`.
pub(crate) fn ata_seeds<'s>(owner: &'s Address, mint: &'s Address, token_program: &'s Address) -> [&'s [u8]; 3] {
    [owner.as_ref(), token_program.as_ref(), mint.as_ref()]
}

/// A mint of either token program.
pub struct Mint {
    pub token_program: Address,
    pub decimals: u8,
    pub supply: u64,
}

/// The offset of the supply in a mint of either token program.
const SUPPLY: usize = 36;

impl Mint {
    /// `None` for an account that is not a mint of SPL Token or Token-2022.
    #[allow(clippy::disallowed_methods, reason = "this is the loader of a mint of either token program")]
    pub fn read(account: &AccountView) -> Option<Self> {
        // allow-account-check: either token program can own a mint
        let token_program = [TOKEN, TOKEN_2022].into_iter().find(|program| account.owned_by(program))?;
        let data = account.try_borrow().ok()?;
        let owner = &spec_address(&token_program);
        let decimals = mint_decimals(&spec_address(account.address()), Some(MintAccount { owner, data: &data }))?;

        let supply = u64::from_le_bytes(*data.get(SUPPLY..)?.first_chunk::<8>()?);

        Some(Self { token_program, decimals, supply })
    }

    pub fn loaded(account: &Loaded<Self>) -> Result<Self, ProgramError> {
        Self::read(account).ok_or(ProgramError::InvalidAccountData)
    }

    /// `None` for a mint that no program created yet, or that a program closed.
    pub fn created(account: &Loaded<Option<Self>>) -> Option<Self> {
        Self::read(account)
    }
}

impl AccountKind for Mint {
    fn matches(account: &AccountView) -> bool {
        Self::read(account).is_some()
    }
}

/// A mint, or the System program, which a request names for SOL.
pub struct MintOrSol;

impl AccountKind for MintOrSol {
    fn matches(account: &AccountView) -> bool {
        *account.address() == SYSTEM || Mint::matches(account)
    }
}

impl MintOrSol {
    /// `None` for SOL.
    pub fn mint(account: &Loaded<Self>) -> Result<Option<Mint>, ProgramError> {
        match *account.address() == SYSTEM {
            true => Ok(None),
            false => Mint::read(account).map(Some).ok_or(ProgramError::InvalidAccountData),
        }
    }
}

/// A token account of either token program, read in place.
pub struct TokenAccount<'a> {
    identity: TokenIdentity,
    data: Ref<'a, [u8]>,
}

impl TokenAccount<'_> {
    pub fn mint(&self) -> Option<&[u8]> {
        self.data.get(MINT)
    }

    pub fn owner(&self) -> Option<&[u8]> {
        self.data.get(OWNER)
    }

    /// A token account of `token_program` that holds `mint` for `owner`.
    pub fn holds(&self, owner: &Address, mint: &Address, token_program: &Address) -> bool {
        self.identity.program.address() == spec_address(token_program)
            && self.identity.mint == spec_address(mint)
            && self.identity.authority == spec_address(owner)
    }

    pub fn holding(&self, owner: &Address, mint: &Address, token_program: &Address) -> Option<TokenHolding<'_>> {
        self.holds(owner, mint, token_program).then_some(TokenHolding(&self.data))
    }
}

impl AccountKind for TokenAccount<'_> {
    fn matches(account: &AccountView) -> bool {
        matches!(token_slot(account), Ok(Slot::Initialized(_)))
    }
}

pub struct TokenHolding<'a>(&'a [u8]);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenAmount(u64);

impl TokenAmount {
    pub fn raw(self) -> u64 {
        self.0
    }
}

impl TokenHolding<'_> {
    pub fn amount(&self) -> Result<TokenAmount, BuildError> {
        let amount = self.0.get(AMOUNT).and_then(|bytes| bytes.first_chunk::<8>());

        amount.map(|bytes| TokenAmount(u64::from_le_bytes(*bytes))).ok_or(BuildError::WrongAccounts)
    }
}

/// `account` as a token account of either token program. An account that the System program owns
/// with no data is not created yet, whatever its lamports.
#[allow(clippy::disallowed_methods, reason = "this is the loader of a token account of either token program")]
pub fn token_slot(account: &AccountView) -> Result<Slot<TokenAccount<'_>>, BuildError> {
    if is_uninitialized(account) {
        return Ok(Slot::Uninitialized);
    }

    let data = account.try_borrow().map_err(|_| BuildError::WrongAccounts)?;
    let identity = TokenState::parse(&spec_address(account.owner()), &data).and_then(TokenState::identity);

    Ok(match identity {
        Some(identity) => Slot::Initialized(TokenAccount { identity, data }),
        None => Slot::Foreign,
    })
}

pub fn token_account_amount(
    account: &AccountView,
    owner: &Address,
    mint: &Address,
    token_program: &Address,
) -> Result<Option<TokenAmount>, BuildError> {
    match token_slot(account)? {
        Slot::Uninitialized => Ok(None),
        Slot::Initialized(token) => {
            let holding = token.holding(owner, mint, token_program).ok_or(BuildError::WrongAccounts)?;

            holding.amount().map(Some)
        }
        Slot::Foreign => Err(BuildError::WrongAccounts),
    }
}

/// A read recipe passes the associated address that it derives from its owner input.
pub fn associated_token_amount(
    account: &AccountView,
    mint: &Address,
    token_program: &Address,
) -> Result<Option<TokenAmount>, BuildError> {
    match token_slot(account)? {
        Slot::Uninitialized => Ok(None),
        Slot::Initialized(token) => {
            let owner = Address::new_from_array(token.identity.authority.0);
            Address::try_find_program_address(&ata_seeds(&owner, mint, token_program), &ASSOCIATED_TOKEN)
                .filter(|(address, _)| address == account.address())
                .ok_or(BuildError::WrongAccounts)?;
            let holding = token.holding(&owner, mint, token_program).ok_or(BuildError::WrongAccounts)?;

            holding.amount().map(Some)
        }
        Slot::Foreign => Err(BuildError::WrongAccounts),
    }
}

impl Build<'_> {
    /// The associated token account of `owner` for `mint`, derived with the next bump, as
    /// [`Build::program_address`] derives it.
    pub fn associated_token_address(
        &mut self,
        owner: &Address,
        mint: &Address,
        token_program: &Address,
    ) -> Result<Address, BuildError> {
        self.program_address(&ata_seeds(owner, mint, token_program), &ASSOCIATED_TOKEN)
    }

    /// Creates the associated token account of `owner` for `mint` when it does not exist, with the
    /// rent payer funding it. Returns its address.
    pub fn create_associated_token_account_idempotent(
        &mut self,
        owner: &Address,
        mint: &Address,
        token_program: &Address,
    ) -> Result<Address, BuildError> {
        let account = self.associated_token_address(owner, mint, token_program)?;

        self.create_associated_token_account_idempotent_at(&account, owner, mint, token_program)?;

        Ok(account)
    }

    /// The same instruction for an `account` that the caller already holds, such as an associated
    /// token account that the implementation derives. It saves the derivation. The ATA program checks
    /// that `account` is the associated token account of `owner` and `mint`.
    pub fn create_associated_token_account_idempotent_at(
        &mut self,
        account: &Address,
        owner: &Address,
        mint: &Address,
        token_program: &Address,
    ) -> Result<(), BuildError> {
        self.create_associated_token_account_funded_by(Meta::rent_payer(), account, owner, mint, token_program)
    }

    /// The same instruction with `funder` paying the rent, such as an owner that funds its own
    /// wrapped SOL account.
    pub(crate) fn create_associated_token_account_funded_by(
        &mut self,
        funder: Meta,
        account: &Address,
        owner: &Address,
        mint: &Address,
        token_program: &Address,
    ) -> Result<(), BuildError> {
        let accounts = [
            funder,
            Meta::writable(account),
            Meta::readonly(owner),
            Meta::readonly(mint),
            Meta::readonly(&SYSTEM),
            Meta::readonly(token_program),
        ];

        self.instruction(&ASSOCIATED_TOKEN, &accounts, &[CREATE_IDEMPOTENT])
    }

    /// Creates `account`, the associated token account of `owner` for `mint`, idempotently, whether
    /// or not it exists. Anyone can create the account, so a create only when it is missing would
    /// change the build between the plan and the transaction. An existing account that is not that
    /// token account fails the build. The ATA program checks the address.
    pub fn ensure_associated_token_account(
        &mut self,
        account: &AccountView,
        owner: &Address,
        mint: &Address,
        token_program: &Address,
    ) -> Result<(), BuildError> {
        match token_slot(account)? {
            Slot::Uninitialized => {
                self.create_associated_token_account_idempotent_at(account.address(), owner, mint, token_program)
            }
            Slot::Initialized(token) if token.holds(owner, mint, token_program) => {
                self.create_associated_token_account_idempotent_at(account.address(), owner, mint, token_program)
            }
            Slot::Initialized(_) | Slot::Foreign => Err(BuildError::WrongAccounts),
        }
    }

    /// `transferChecked`, with `extra_accounts` after the four that it names, such as the accounts
    /// of a Token-2022 transfer hook.
    pub fn transfer_checked(&mut self, transfer: &TransferChecked<'_>) -> Result<(), BuildError> {
        let base = [
            Meta::writable(transfer.source),
            Meta::readonly(transfer.mint),
            Meta::writable(transfer.destination),
            Meta::signer(transfer.authority),
        ];
        let accounts: alloc::vec::Vec<Meta> = base.into_iter().chain(transfer.extra_accounts.iter().copied()).collect();
        let data = [&[TRANSFER_CHECKED][..], &transfer.amount.to_le_bytes(), &[transfer.decimals]].concat();

        self.instruction(transfer.token_program, &accounts, &data)
    }

    /// A memo of the Memo program v2, signed by `signers`.
    pub fn memo(&mut self, signers: &[&Address], text: &[u8]) -> Result<(), BuildError> {
        let accounts: alloc::vec::Vec<Meta> = signers.iter().map(|signer| Meta::signer(signer)).collect();

        self.instruction(&crate::programs::MEMO, &accounts, text)
    }
}

/// The accounts and values of a `transferChecked`.
pub struct TransferChecked<'a> {
    pub token_program: &'a Address,
    pub source: &'a Address,
    pub mint: &'a Address,
    pub destination: &'a Address,
    pub authority: &'a Address,
    pub amount: u64,
    pub decimals: u8,
    pub extra_accounts: &'a [Meta],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::TOKEN;

    fn address(text: &str) -> Address {
        Address::from_str_const(text)
    }

    #[test]
    fn derives_a_known_mainnet_associated_token_account() {
        let owner = address("9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM");
        let usdc = address("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");

        let found = Address::try_find_program_address(&ata_seeds(&owner, &usdc, &TOKEN), &ASSOCIATED_TOKEN);

        assert_eq!(found.map(|(address, _)| address), Some(address("FGETo8T8wMcN2wCjav8VK6eh3dLk63evNDPxzLSJra8B")));
    }

    #[test]
    fn the_program_constants_are_their_addresses() {
        assert_eq!(TOKEN, address("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"));
        assert_eq!(crate::programs::TOKEN_2022, address("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"));
        assert_eq!(ASSOCIATED_TOKEN, address("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"));
        assert_eq!(crate::programs::MEMO, address("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"));
    }
}
