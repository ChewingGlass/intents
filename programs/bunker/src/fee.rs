//! The fee clause binds the amount, mint and recipient. Payment follows the checked intent.
//!
//! The payment's accounts start the remaining accounts of `execute`: the recipient and the mint,
//! which is the System program for SOL. A token fee then names the vault's associated token
//! account, the recipient's, and the token program. So the text's mint and recipient fix every
//! account of the payment, and the mint's owner fixes the token program.

use core::num::NonZeroU64;

use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer};
use pinocchio::instruction::{InstructionAccount, InstructionView};
use sdp_intents_bunker_text::RelayFee;
use sdp_intents_spec::mint::{mint_decimals, MintAccount};
use sdp_intents_spec::token::{TokenAccount, TokenIdentity, TokenProgram};
use sdp_intents_spec::Address as SpecAddress;

use crate::state::ApprovedVault;
use crate::BunkerError;

const SYSTEM: Address = Address::new_from_array([0; 32]);
const ASSOCIATED_TOKEN: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

enum FeeAsset<'a> {
    Sol,
    Token { source: &'a AccountView, destination: &'a AccountView, program: &'a AccountView },
}

pub(crate) struct RelayPayment<'a> {
    terms: RelayFee,
    mint: &'a AccountView,
    recipient: &'a AccountView,
    asset: FeeAsset<'a>,
    intent_accounts: &'a [AccountView],
}

impl<'a> RelayPayment<'a> {
    /// The mint selects the layout of the accounts after the recipient and the mint.
    pub(crate) fn parse(amount: u64, vault: &Address, remaining: &'a [AccountView]) -> Result<Self> {
        let [recipient, mint, remaining @ ..] = remaining else { return Err(BunkerError::WrongAccount.into()) };
        require!(recipient.is_writable() && recipient.address() != vault, BunkerError::WrongAccount);

        let amount = NonZeroU64::new(amount).ok_or(BunkerError::BadData)?;
        let terms = RelayFee {
            amount,
            mint: sdp_intents_spec::Address(mint.address().to_bytes()),
            recipient: sdp_intents_spec::Address(recipient.address().to_bytes()),
        };

        if *mint.address() == SYSTEM {
            return Ok(Self { terms, mint, recipient, asset: FeeAsset::Sol, intent_accounts: remaining });
        }

        let [source, destination, program, intent_accounts @ ..] = remaining else {
            return Err(BunkerError::WrongAccount.into());
        };

        TokenProgram::from_address(&spec(program.address())).ok_or(BunkerError::WrongAccount)?;
        require!(mint.owner() == program.address(), BunkerError::WrongAccount);
        require!(source.address() != destination.address(), BunkerError::WrongAccount);
        require!(
            *source.address() == associated_token_account(vault, mint.address(), program.address()),
            BunkerError::WrongAccount
        );
        require!(
            *destination.address() == associated_token_account(recipient.address(), mint.address(), program.address()),
            BunkerError::WrongAccount
        );

        Ok(Self { terms, mint, recipient, asset: FeeAsset::Token { source, destination, program }, intent_accounts })
    }

    pub(crate) fn terms(&self) -> RelayFee {
        self.terms
    }
    pub(crate) fn intent_accounts(&self) -> &[AccountView] {
        self.intent_accounts
    }

    pub(crate) fn pay(self, vault: &AccountView, signer: &ApprovedVault) -> Result<()> {
        let signer_seeds = signer.signer_seeds().map(Seed::from);
        let signer = Signer::from(signer_seeds.as_slice());

        match self.asset {
            FeeAsset::Sol => self.pay_sol(vault, signer),
            FeeAsset::Token { source, destination, program } => {
                self.pay_token(vault, source, destination, program, signer)
            }
        }
    }

    fn pay_sol(&self, vault: &AccountView, signer: Signer<'_, '_>) -> Result<()> {
        let metas = [
            InstructionAccount::new(vault.address(), true, true),
            InstructionAccount::new(self.recipient.address(), true, false),
        ];
        let mut data = [0; 12];
        let (tag, amount) = data.split_at_mut(4);
        tag.copy_from_slice(&2u32.to_le_bytes());
        amount.copy_from_slice(&self.terms.amount.get().to_le_bytes());
        let instruction = InstructionView { program_id: &SYSTEM, accounts: &metas, data: &data };

        invoke_signed_with_slice(&instruction, &[*vault, *self.recipient], &[signer])
    }

    fn pay_token(
        &self,
        vault: &AccountView,
        source: &AccountView,
        destination: &AccountView,
        program: &AccountView,
        signer: Signer<'_, '_>,
    ) -> Result<()> {
        // The intent can change token accounts. Check the payment accounts after that CPI.
        token_balance(source, self.mint, vault.address(), program.address())?;
        let before = token_balance(destination, self.mint, self.recipient.address(), program.address())?;
        let decimals = decimals(self.mint)?;
        let metas = [
            InstructionAccount::new(source.address(), true, false),
            InstructionAccount::new(self.mint.address(), false, false),
            InstructionAccount::new(destination.address(), true, false),
            InstructionAccount::new(vault.address(), false, true),
        ];
        let mut data = [0; 10];
        let (tag, rest) = data.split_at_mut(1);
        let (amount, scale) = rest.split_at_mut(8);
        tag.copy_from_slice(&[12]);
        amount.copy_from_slice(&self.terms.amount.get().to_le_bytes());
        scale.copy_from_slice(&[decimals]);
        let instruction = InstructionView { program_id: program.address(), accounts: &metas, data: &data };
        invoke_signed_with_slice(&instruction, &[*source, *self.mint, *destination, *vault], &[signer])?;

        let after = token_balance(destination, self.mint, self.recipient.address(), program.address())?;
        require!(after.checked_sub(before) == Some(self.terms.amount.get()), BunkerError::WrongAccount);
        Ok(())
    }
}

pub(crate) fn associated_token_account(owner: &Address, mint: &Address, program: &Address) -> Address {
    anchor_lang::find_program_address(&[owner.as_ref(), program.as_ref(), mint.as_ref()], &ASSOCIATED_TOKEN).0
}

/// The balance of `view`, which must be a token account of `program` for `mint` and `owner`.
fn token_balance(view: &AccountView, mint: &AccountView, owner: &Address, program: &Address) -> Result<u64> {
    let program = TokenProgram::from_address(&spec(program)).ok_or(BunkerError::WrongAccount)?;
    let expected = TokenIdentity { program, mint: spec(mint.address()), authority: spec(owner) };
    let data = view.try_borrow()?;
    let account = TokenAccount::parse(&spec(view.owner()), &data).ok_or(BunkerError::WrongAccount)?;
    require!(account.identity() == Some(expected), BunkerError::WrongAccount);

    account.balance().ok_or(BunkerError::BadData.into())
}

fn decimals(mint: &AccountView) -> Result<u8> {
    let data = mint.try_borrow()?;
    let account = MintAccount { owner: &spec(mint.owner()), data: &data };

    mint_decimals(&spec(mint.address()), Some(account)).ok_or(BunkerError::BadData.into())
}

fn spec(address: &Address) -> SpecAddress {
    SpecAddress(address.to_bytes())
}
