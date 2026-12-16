use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::Zeroable;
use intents_guards::{known_native_kind, sol_controllers, GuardedAccount};
use intents_spec::token::{DelegationState, TokenAccount, TokenProgram, TOKEN_2022_PROGRAM, WRAPPED_SOL};
use intents_spec::wire::PodU64;
use intents_spec::{Address as SpecAddress, REGISTRY_PROGRAM};

use crate::authenticate::{system_wallet, VECTOR};
use crate::code::{CloseAuthority, CloseAuthorityCode, TokenKind, TokenKindCode};
use crate::error::GuardError;
use crate::state::{address, Holding};

pub const SOL: SpecAddress = SpecAddress([0; 32]);

pub struct HoldingReader;

impl HoldingReader {
    pub fn read(view: &AccountView, wallet: &SpecAddress) -> Result<Holding> {
        let key = address(view);
        let owner = SpecAddress(view.owner().to_bytes());
        let data = view.try_borrow()?;
        let mut holding = Holding::zeroed();
        if key == *wallet {
            if owner == SOL && data.is_empty() {
                holding.lamports = PodU64::new(view.lamports());
            }

            return Ok(holding);
        }

        if view.owned_by(&VECTOR) {
            holding.lamports = PodU64::new(wallet_vector_lamports(view, &data, wallet)?);

            return Ok(holding);
        }

        let account = GuardedAccount { address: key, owner, lamports: view.lamports(), data: &data };
        let controls = sol_controllers(&account, &[]).map_err(|_| ProgramError::InvalidAccountData)?;
        if controls.contains(wallet) {
            holding.lamports = PodU64::new(view.lamports());
        }

        let Some(token) = TokenAccount::parse(&owner, &data) else {
            // A Token-2022 mint or multisig holds value that the guard cannot measure.
            require!(owner != TOKEN_2022_PROGRAM, ProgramError::InvalidAccountData);
            require!(measurable(&account), GuardError::Unmeasured);

            return Ok(holding);
        };

        let identity = token.identity().ok_or(ProgramError::InvalidAccountData)?;
        if identity.authority != *wallet {
            return Ok(holding);
        }

        let close = token.close_authority().ok_or(ProgramError::InvalidAccountData)?;
        let delegation = token.delegation().ok_or(ProgramError::InvalidAccountData)?;
        let (delegate, allowance) = match delegation {
            DelegationState::None => (SOL, 0),
            DelegationState::Some(delegation) => (delegation.delegate, delegation.allowance),
        };

        holding.mint = identity.mint;
        holding.closes = CloseAuthorityCode::new(match close.unwrap_or(*wallet) == *wallet {
            true => CloseAuthority::Wallet,
            false => CloseAuthority::Other,
        });
        holding.token_kind = TokenKindCode::new(match identity.program {
            TokenProgram::Spl => TokenKind::Spl,
            TokenProgram::Token2022 => TokenKind::Token2022,
        });
        holding.delegate = delegate;
        holding.allowance = PodU64::new(allowance);
        if holding.mint != WRAPPED_SOL {
            holding.tokens = PodU64::new(token.balance().ok_or(ProgramError::InvalidAccountData)?);
        }

        Ok(holding)
    }
}

/// Whether the guard can read the wallet's value in `account`. An account of a kind that the guard
/// does not know can hold the wallet's value, so the guard refuses the span. Reading it as zero lets
/// the span take that value with no loss counted. The registry's and the guard's own accounts hold
/// none of the wallet's value.
fn measurable(account: &GuardedAccount<'_>) -> bool {
    account.owner == REGISTRY_PROGRAM || account.owner.0 == crate::ID.to_bytes() || known_native_kind(account)
}

/// The lamports of `wallet`'s own Vector account, which `Withdraw` and `Close` can take. `Close` takes
/// the rent reserve too, so the count includes it. Any other Vector-owned account, such as a nonce
/// account, holds none of the wallet's SOL.
fn wallet_vector_lamports(vector: &AccountView, data: &[u8], wallet: &SpecAddress) -> Result<u64> {
    let Ok(signer) = system_wallet(vector, data) else { return Ok(0) };
    if signer.as_ref() != wallet.0 {
        return Ok(0);
    }

    Ok(vector.lamports())
}

pub struct Loss {
    pub mint: SpecAddress,
    pub before: u128,
    after: u128,
    exposed: u128,
}

impl Loss {
    pub fn amount(&self) -> Result<u128> {
        self.before.saturating_sub(self.after).checked_add(self.exposed).ok_or(ProgramError::ArithmeticOverflow)
    }

    fn of(mint: SpecAddress) -> Self {
        Self { mint, before: 0, after: 0, exposed: 0 }
    }

    fn add(&mut self, before: u64, after: u64) -> Result<()> {
        self.before = add(self.before, before)?;
        self.after = add(self.after, after)?;
        Ok(())
    }
}

pub struct Losses(Vec<Loss>);

impl Losses {
    pub fn new(outflow: u64) -> Self {
        Self(alloc::vec![Loss { exposed: u128::from(outflow), ..Loss::of(SOL) }])
    }

    pub fn iter(&self) -> impl Iterator<Item = &Loss> {
        self.0.iter()
    }

    fn of(&mut self, mint: SpecAddress) -> Result<&mut Loss> {
        if let Some(index) = self.0.iter().position(|loss| loss.mint == mint) {
            return self.0.get_mut(index).ok_or(ProgramError::InvalidAccountData);
        }

        self.0.push(Loss::of(mint));

        self.0.last_mut().ok_or(ProgramError::InvalidAccountData)
    }

    pub fn track(&mut self, before: &Holding, after: &Holding) -> Result<()> {
        self.of(SOL)?.add(before.lamports.get(), after.lamports.get())?;
        let before_kind = before.token_kind.get()?;
        let after_kind = after.token_kind.get()?;
        let keeps_close_authority =
            before.closes.get()? == CloseAuthority::Other || after.closes.get()? == CloseAuthority::Wallet;
        let retained = before_kind == after_kind && before.mint == after.mint && keeps_close_authority;

        if before_kind != TokenKind::None {
            self.of(before.mint)?.add(before.tokens.get(), 0)?;
        }

        if after_kind != TokenKind::None {
            let mint = after.mint;
            if retained || before_kind == TokenKind::None || before.mint != after.mint {
                self.of(mint)?.add(0, after.tokens.get())?;
            }

            let prior = if retained && before.delegate == after.delegate { before.allowance.get() } else { 0 };
            let approved = after.allowance.get().saturating_sub(prior);
            let delegated = self.of(if mint == WRAPPED_SOL { SOL } else { mint })?;
            delegated.exposed = add(delegated.exposed, approved)?;
        }

        Ok(())
    }
}

fn add(total: u128, amount: u64) -> Result<u128> {
    total.checked_add(u128::from(amount)).ok_or(ProgramError::ArithmeticOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    const USDC: SpecAddress = SpecAddress([2; 32]);

    fn tokens(amount: u64) -> Holding {
        Holding {
            mint: USDC,
            token_kind: TokenKindCode::new(TokenKind::Spl),
            closes: CloseAuthorityCode::new(CloseAuthority::Wallet),
            tokens: PodU64::new(amount),
            ..Holding::zeroed()
        }
    }

    fn debit(losses: &Losses, mint: SpecAddress) -> Result<u128> {
        losses.iter().find(|loss| loss.mint == mint).ok_or(ProgramError::InvalidArgument)?.amount()
    }

    #[test]
    fn internal_transfers_net_and_intermediate_losses_remain() {
        let mut losses = Losses::new(0);
        losses.track(&tokens(25), &tokens(0)).unwrap();
        losses.track(&tokens(0), &tokens(25)).unwrap();
        assert_eq!(debit(&losses, USDC), Ok(0));

        let mut losses = Losses::new(0);
        losses.track(&tokens(25), &tokens(0)).unwrap();
        losses.track(&tokens(0), &tokens(5)).unwrap();
        assert_eq!(debit(&losses, USDC), Ok(20));
    }

    #[test]
    fn a_new_delegate_or_an_increased_allowance_counts() {
        let before = Holding { delegate: SpecAddress([3; 32]), allowance: PodU64::new(6), ..tokens(25) };
        let approved = Holding { allowance: PodU64::new(10), ..before };
        let mut losses = Losses::new(0);
        losses.track(&before, &approved).unwrap();
        assert_eq!(debit(&losses, USDC), Ok(4));

        let substitute = Holding { delegate: SpecAddress([4; 32]), ..approved };
        let mut losses = Losses::new(0);
        losses.track(&before, &substitute).unwrap();
        assert_eq!(debit(&losses, USDC), Ok(10));
    }

    #[test]
    fn losing_token_ownership_or_close_authority_counts_the_entire_balance() {
        for after in
            [Holding::zeroed(), Holding { closes: CloseAuthorityCode::new(CloseAuthority::Other), ..tokens(25) }]
        {
            let mut losses = Losses::new(0);
            losses.track(&tokens(25), &after).unwrap();
            assert_eq!(debit(&losses, USDC), Ok(25));
        }
    }

    #[test]
    fn a_token_2022_holding_counts_its_losses_as_spl_token_does() {
        let held = Holding { token_kind: TokenKindCode::new(TokenKind::Token2022), ..tokens(25) };
        let approved = Holding { delegate: SpecAddress([3; 32]), allowance: PodU64::new(10), ..held };
        for (after, loss) in [
            (Holding::zeroed(), 25),
            (Holding { closes: CloseAuthorityCode::new(CloseAuthority::Other), ..held }, 25),
            (approved, 10),
        ] {
            let mut losses = Losses::new(0);
            losses.track(&held, &after).unwrap();
            assert_eq!(debit(&losses, USDC), Ok(loss));
        }
    }

    #[test]
    fn a_wallet_assignment_and_post_span_outflow_are_both_losses() {
        let before = Holding { lamports: PodU64::new(25), ..Holding::zeroed() };
        let mut losses = Losses::new(2);
        losses.track(&before, &Holding::zeroed()).unwrap();
        assert_eq!(debit(&losses, SOL), Ok(27));
    }

    #[test]
    fn closing_the_wallets_vector_account_loses_its_rent_reserve() {
        let rent_reserve = 1_500_000;
        let before = Holding { lamports: PodU64::new(rent_reserve + 40), ..Holding::zeroed() };
        let mut losses = Losses::new(0);
        losses.track(&before, &Holding::zeroed()).unwrap();
        assert_eq!(debit(&losses, SOL), Ok(u128::from(rent_reserve + 40)));

        let withdrawn = Holding { lamports: PodU64::new(rent_reserve), ..Holding::zeroed() };
        let mut losses = Losses::new(0);
        losses.track(&before, &withdrawn).unwrap();
        assert_eq!(debit(&losses, SOL), Ok(40));
    }

    fn account<'a>(owner: SpecAddress, data: &'a [u8]) -> GuardedAccount<'a> {
        GuardedAccount { address: SpecAddress([7; 32]), owner, lamports: 1_000_000, data }
    }

    #[test]
    fn an_account_of_an_unknown_kind_is_not_measurable() {
        let pool = SpecAddress([9; 32]);
        assert!(!measurable(&account(pool, &[1, 2, 3])));
        assert!(!measurable(&account(SOL, &[0; 12])));
        assert!(!measurable(&account(intents_spec::token::TOKEN_PROGRAM, &[0; 355])));
    }

    #[test]
    fn a_known_kind_and_the_registrys_own_accounts_are_measurable() {
        assert!(measurable(&account(SOL, &[])));
        assert!(measurable(&account(REGISTRY_PROGRAM, &[1, 2, 3])));
        assert!(measurable(&account(SpecAddress(crate::ID.to_bytes()), &[1, 2, 3])));
        assert!(measurable(&GuardedAccount { lamports: 0, ..account(SpecAddress([9; 32]), &[1]) }));
    }

    #[test]
    fn an_unknown_stored_code_fails_the_count() {
        let corrupt: Holding = *bytemuck::from_bytes(&{
            let mut bytes = [0u8; core::mem::size_of::<Holding>()];
            bytes[88] = 9;
            bytes
        });
        let mut losses = Losses::new(0);
        assert!(losses.track(&corrupt, &Holding::zeroed()).is_err());
    }
}
