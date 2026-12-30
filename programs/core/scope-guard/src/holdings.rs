use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::{CheckedBitPattern, NoUninit, Zeroable};
use intents_guards::{sol_controller, GuardedAccount};
use intents_spec::chain::token::{DelegationState, TokenAccount, TokenProgram, TOKEN_2022_PROGRAM, WRAPPED_SOL};
use intents_spec::wire::{Checked, PodU64};
use intents_spec::Address as SpecAddress;
use vector_signer::VectorAccount;

use crate::code::{CloseAuthority, TokenKind};
use crate::error::GuardError;
use crate::state::{address, Holding};

pub const SOL: SpecAddress = SpecAddress([0; 32]);
const VECTOR: Address = Address::new_from_array(crate::CLUSTER.vector().0);

/// The system PDA that signs for `vector`, or an error when the account is not a Vector account.
fn system_wallet(vector: &AccountView, data: &[u8]) -> Result<Address> {
    let header = VectorAccount::load(data)?;
    let seeds = [vector.address().as_ref(), core::slice::from_ref(&header.system_bump)];

    Address::create_program_address(&seeds, &VECTOR).map_err(|_| GuardError::BadHolding.into())
}

pub struct HoldingReader;

impl HoldingReader {
    /// What `wallet` holds in the account at `view`.
    pub fn read(view: &AccountView, wallet: &SpecAddress) -> Result<Holding> {
        let key = address(view);
        #[allow(clippy::disallowed_methods, reason = "the guard measures an account of any program")]
        let owner = SpecAddress(view.owner().to_bytes());
        // allow-account-check: a balance is what the guard measures
        let lamports = view.lamports();
        #[allow(clippy::disallowed_methods, reason = "the guard measures an account of any program")]
        let data = view.try_borrow()?;

        if key == *wallet {
            let system_account = owner == SOL && data.is_empty();

            return Ok(lamports_holding(if system_account { lamports } else { 0 }));
        }

        // `Withdraw` and `Close` can take the lamports of the wallet's own Vector account, with its rent
        // reserve. Any other Vector account, such as a nonce account, holds none of the wallet's SOL.
        // allow-account-check: the owner selects how the guard measures the account
        if view.owned_by(&VECTOR) {
            let own = system_wallet(view, &data).is_ok_and(|signer| signer.as_ref() == wallet.0);

            return Ok(lamports_holding(if own { lamports } else { 0 }));
        }

        let Some(token) = TokenAccount::parse(&owner, &data) else {
            // A Token-2022 mint or multisig can hold the wallet's tokens, so the guard refuses it. An
            // account of a kind that the guard does not know counts only its lamports, and only when
            // no other key can move them.
            require!(owner != TOKEN_2022_PROGRAM, GuardError::BadHolding);
            let account = GuardedAccount { address: &key, owner: &owner, lamports, data: &data };
            let controller = sol_controller(&account, &[]).map_err(|_| GuardError::BadHolding)?;

            return Ok(lamports_holding(if controller == Some(*wallet) { lamports } else { 0 }));
        };

        with_tokens(lamports, &token, wallet)
    }
}

fn lamports_holding(lamports: u64) -> Holding {
    Holding { lamports: PodU64::new(lamports), ..Holding::zeroed() }
}

/// What `wallet` holds in `token`, which has `lamports`. The owner of a token account can move its
/// lamports, so only an account that `wallet` owns holds any of them. Its lamports count when no
/// other key can close it. Its delegate moves at most the allowance, which counts as spent.
fn with_tokens(lamports: u64, token: &TokenAccount<'_>, wallet: &SpecAddress) -> Result<Holding> {
    let identity = token.identity().ok_or(GuardError::BadHolding)?;
    if identity.authority != *wallet {
        return Ok(lamports_holding(0));
    }

    let close = token.close_authority().ok_or(GuardError::BadHolding)?;
    let closes = match close.unwrap_or(*wallet) == *wallet {
        true => CloseAuthority::Wallet,
        false => CloseAuthority::Other,
    };
    let holding = lamports_holding(if closes == CloseAuthority::Wallet { lamports } else { 0 });
    let token_kind = match identity.program {
        TokenProgram::Spl => TokenKind::Spl,
        TokenProgram::Token2022 => TokenKind::Token2022,
    };
    let delegation = token.delegation().ok_or(GuardError::BadHolding)?;
    let (delegate, allowance) = match delegation {
        DelegationState::None => (SOL, 0),
        DelegationState::Some(delegation) => (delegation.delegate, delegation.allowance),
    };
    let wrapped = identity.mint == WRAPPED_SOL;
    // The lamports of an account that the wallet can close already hold its wrapped SOL.
    let tokens = match wrapped && closes == CloseAuthority::Wallet {
        true => 0,
        false => token.balance().ok_or(GuardError::BadHolding)?,
    };

    Ok(Holding {
        mint: if wrapped { SOL } else { identity.mint },
        closes: closes.into(),
        token_kind: token_kind.into(),
        delegate,
        allowance: PodU64::new(allowance),
        tokens: PodU64::new(tokens),
        ..holding
    })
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
    /// The relay fee, with room for the mints of `holders` accounts. A holding names one mint before
    /// and one after, so the list never grows.
    pub fn new(relay_fee: u64, holders: usize) -> Self {
        let mut losses = Vec::with_capacity(holders.saturating_mul(2).saturating_add(1));
        losses.push(Loss { exposed: u128::from(relay_fee), ..Loss::of(SOL) });

        Self(losses)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Loss> {
        self.0.iter()
    }

    fn of(&mut self, mint: SpecAddress) -> Result<&mut Loss> {
        if let Some(index) = self.0.iter().position(|loss| loss.mint == mint) {
            return self.0.get_mut(index).ok_or(GuardError::BadHolding.into());
        }

        self.0.push(Loss::of(mint));

        self.0.last_mut().ok_or(GuardError::BadHolding.into())
    }

    pub fn track(&mut self, before: &Holding, after: &Holding) -> Result<()> {
        self.of(SOL)?.add(before.lamports.get(), after.lamports.get())?;
        let before_kind = decode(before.token_kind)?;
        let after_kind = decode(after.token_kind)?;
        let keeps_close_authority =
            decode(before.closes)? == CloseAuthority::Other || decode(after.closes)? == CloseAuthority::Wallet;
        let retained = before_kind == after_kind && before.mint == after.mint && keeps_close_authority;

        if before_kind != TokenKind::None {
            self.of(before.mint)?.add(before.tokens.get(), 0)?;
        }

        if after_kind != TokenKind::None {
            let mint = after.mint;
            let new_mint = before_kind == TokenKind::None || before.mint != mint;
            // Another key can close this account and take its wrapped SOL, so added SOL is no gain.
            let kept = match mint == SOL {
                true => after.tokens.get().min(before.tokens.get()),
                false => after.tokens.get(),
            };
            if retained || (new_mint && mint != SOL) {
                self.of(mint)?.add(0, kept)?;
            }

            let prior = if retained && before.delegate == after.delegate { before.allowance.get() } else { 0 };
            let approved = after.allowance.get().saturating_sub(prior);
            let delegated = self.of(mint)?;
            delegated.exposed = add(delegated.exposed, approved)?;
        }

        Ok(())
    }
}

fn decode<E: CheckedBitPattern + NoUninit>(code: Checked<E, 1>) -> Result<E> {
    code.get().map_err(|_| GuardError::BadHolding.into())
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
            token_kind: TokenKind::Spl.into(),
            closes: CloseAuthority::Wallet.into(),
            tokens: PodU64::new(amount),
            ..Holding::zeroed()
        }
    }

    fn debit(losses: &Losses, mint: SpecAddress) -> Result<u128> {
        losses.iter().find(|loss| loss.mint == mint).ok_or(ProgramError::InvalidArgument)?.amount()
    }

    #[test]
    fn internal_transfers_net_and_intermediate_losses_remain() {
        let mut losses = Losses::new(0, 2);
        losses.track(&tokens(25), &tokens(0)).unwrap();
        losses.track(&tokens(0), &tokens(25)).unwrap();
        assert_eq!(debit(&losses, USDC), Ok(0));

        let mut losses = Losses::new(0, 2);
        losses.track(&tokens(25), &tokens(0)).unwrap();
        losses.track(&tokens(0), &tokens(5)).unwrap();
        assert_eq!(debit(&losses, USDC), Ok(20));
    }

    #[test]
    fn a_new_delegate_or_an_increased_allowance_counts() {
        let before = Holding { delegate: SpecAddress([3; 32]), allowance: PodU64::new(6), ..tokens(25) };
        let approved = Holding { allowance: PodU64::new(10), ..before };
        let mut losses = Losses::new(0, 2);
        losses.track(&before, &approved).unwrap();
        assert_eq!(debit(&losses, USDC), Ok(4));

        let substitute = Holding { delegate: SpecAddress([4; 32]), ..approved };
        let mut losses = Losses::new(0, 2);
        losses.track(&before, &substitute).unwrap();
        assert_eq!(debit(&losses, USDC), Ok(10));
    }

    #[test]
    fn losing_token_ownership_or_close_authority_counts_the_entire_balance() {
        for after in [Holding::zeroed(), Holding { closes: CloseAuthority::Other.into(), ..tokens(25) }] {
            let mut losses = Losses::new(0, 2);
            losses.track(&tokens(25), &after).unwrap();
            assert_eq!(debit(&losses, USDC), Ok(25));
        }
    }

    #[test]
    fn a_token_2022_holding_counts_its_losses_as_spl_token_does() {
        let held = Holding { token_kind: TokenKind::Token2022.into(), ..tokens(25) };
        let approved = Holding { delegate: SpecAddress([3; 32]), allowance: PodU64::new(10), ..held };
        for (after, loss) in
            [(Holding::zeroed(), 25), (Holding { closes: CloseAuthority::Other.into(), ..held }, 25), (approved, 10)]
        {
            let mut losses = Losses::new(0, 2);
            losses.track(&held, &after).unwrap();
            assert_eq!(debit(&losses, USDC), Ok(loss));
        }
    }

    #[test]
    fn a_wallet_assignment_and_the_relay_fee_are_both_losses() {
        let before = Holding { lamports: PodU64::new(25), ..Holding::zeroed() };
        let mut losses = Losses::new(2, 2);
        losses.track(&before, &Holding::zeroed()).unwrap();
        assert_eq!(debit(&losses, SOL), Ok(27));
    }

    #[test]
    fn closing_the_wallets_vector_account_loses_its_rent_reserve() {
        let rent_reserve = 1_500_000;
        let before = Holding { lamports: PodU64::new(rent_reserve + 40), ..Holding::zeroed() };
        let mut losses = Losses::new(0, 2);
        losses.track(&before, &Holding::zeroed()).unwrap();
        assert_eq!(debit(&losses, SOL), Ok(u128::from(rent_reserve + 40)));

        let withdrawn = Holding { lamports: PodU64::new(rent_reserve), ..Holding::zeroed() };
        let mut losses = Losses::new(0, 2);
        losses.track(&before, &withdrawn).unwrap();
        assert_eq!(debit(&losses, SOL), Ok(40));
    }

    #[test]
    fn wrapped_sol_that_another_key_can_close_counts_once() {
        let closed_by_wallet = Holding { mint: SOL, lamports: PodU64::new(27), ..tokens(0) };
        let closed_by_other = |amount| Holding { mint: SOL, closes: CloseAuthority::Other.into(), ..tokens(amount) };
        let cases = [
            (closed_by_other(25), closed_by_other(5), 20),
            (closed_by_other(25), closed_by_other(40), 0),
            (closed_by_other(25), Holding::zeroed(), 25),
            (closed_by_other(25), closed_by_wallet, 0),
            (closed_by_wallet, closed_by_other(25), 27),
        ];

        for (before, after, loss) in cases {
            let mut losses = Losses::new(0, 2);
            losses.track(&before, &after).unwrap();
            assert_eq!(debit(&losses, SOL), Ok(loss));
        }
    }

    /// The wallet sends 25 of SOL into an account that another key can close.
    #[test]
    fn sol_moved_where_another_key_can_close_stays_a_loss() {
        let wallet = |lamports| Holding { lamports: PodU64::new(lamports), ..Holding::zeroed() };
        let closed_by_other = |amount| Holding { mint: SOL, closes: CloseAuthority::Other.into(), ..tokens(amount) };

        for (before, after) in [
            (Holding::zeroed(), closed_by_other(25)),
            (closed_by_other(5), closed_by_other(30)),
            (tokens(25), closed_by_other(25)),
        ] {
            let mut losses = Losses::new(0, 2);
            losses.track(&wallet(25), &wallet(0)).unwrap();
            losses.track(&before, &after).unwrap();
            assert_eq!(debit(&losses, SOL), Ok(25));
        }
    }

    #[test]
    fn an_unknown_stored_code_fails_the_count() {
        let corrupt: Holding = *bytemuck::from_bytes(&{
            let mut bytes = [0u8; core::mem::size_of::<Holding>()];
            bytes[88] = 9;
            bytes
        });
        let mut losses = Losses::new(0, 2);
        assert!(losses.track(&corrupt, &Holding::zeroed()).is_err());
    }
}
