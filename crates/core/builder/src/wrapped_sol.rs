//! Native SOL around a token instruction. Programs such as klend and Whirlpool take wrapped SOL, so a
//! build wraps the owner's lamports in a temporary wrapped SOL account before the instruction, and
//! closes it to the owner after it.
//!
//! The account is at a seed of the owner and exists only inside the transaction. So the build is the
//! same whatever the owner's other accounts hold, and the guards see only the owner's SOL. Only the
//! owner can allocate the address. Lamports that someone sent to it first go to the owner with the
//! close. The owner funds the account, and the rent payer funds nothing.
//!
//! A [`Side`] is one token of an operation as the owner holds it. A request names SOL as the System
//! program, and the side trades it as wrapped SOL. Its checks and its open and close calls are the
//! steps that every builder that moves SOL needs.

use intents_engine::token::{self, TOKEN_ACCOUNT_LEN};
use pinocchio::account::AccountView;
use pinocchio::address::Address;

use crate::address::from_spec;
use crate::programs::{SYSTEM, TOKEN};
use crate::refusal::Stop;
use crate::system::{rent_exempt_minimum, CreateAccountWithSeed};
use crate::token::token_account_amount;
use crate::{Build, BuildError, Meta};

/// `So11111111111111111111111111111111111111112`, the native mint of SPL Token.
pub const WRAPPED_SOL: Address = from_spec(token::WRAPPED_SOL);

const SEED: &str = "intents-wrapped-sol";
const INITIALIZE_ACCOUNT_3: u8 = 18;
const CLOSE_ACCOUNT: u8 = 9;

/// How the owner holds a token that the build moves: in its token account of the mint, or as SOL
/// through a temporary wrapped SOL account.
pub enum Holding {
    Token,
    Sol(WrappedSol),
}

impl Holding {
    /// The account that the token instruction takes: `token_account`, or the wrapped SOL account.
    pub fn account<'a>(&'a self, token_account: &'a Address) -> &'a Address {
        match self {
            Self::Token => token_account,
            Self::Sol(wrapped) => &wrapped.account,
        }
    }
}

/// The owner's temporary wrapped SOL account.
pub struct WrappedSol {
    account: Address,
    owner: Address,
}

impl WrappedSol {
    pub fn of(owner: &Address) -> Result<Self, BuildError> {
        let account = seeded(owner)?.address()?;

        Ok(Self { account, owner: *owner })
    }

    pub fn address(&self) -> &Address {
        &self.account
    }

    /// What the owner must hold to wrap `lamports`: those, and the rent of the account until the
    /// close returns it.
    pub fn lamports_needed(&self, lamports: u64) -> Result<u64, BuildError> {
        lamports.checked_add(rent_exempt_minimum(token_account_space()?)?).ok_or(BuildError::TooLarge)
    }
}

fn token_account_space() -> Result<u64, BuildError> {
    u64::try_from(TOKEN_ACCOUNT_LEN).map_err(|_| BuildError::TooLarge)
}

fn seeded(owner: &Address) -> Result<CreateAccountWithSeed<'_>, BuildError> {
    Ok(CreateAccountWithSeed { base: owner, seed: SEED, space: token_account_space()?, owner: &TOKEN })
}

/// The mint that a program trades for a requested mint: wrapped SOL for the System program.
pub fn traded_mint(requested: &Address) -> Address {
    match *requested == SYSTEM {
        true => WRAPPED_SOL,
        false => *requested,
    }
}

/// The mint as a request names it: the System program for wrapped SOL.
pub fn requested_mint(traded: &Address) -> Address {
    match *traded == WRAPPED_SOL {
        true => SYSTEM,
        false => *traded,
    }
}

/// Why the owner cannot pay or receive a side. Each builder names the refusal of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortfall {
    /// The owner holds less than the amount.
    Balance,
    /// The owner holds too little SOL for the rent of the wrapped SOL account.
    WrappedRent,
}

/// One token of an operation as the owner holds it.
pub struct Side {
    mint: Address,
    token_program: Address,
    decimals: u8,
    owner_account: Address,
    holding: Holding,
}

impl Side {
    /// `mint` as a side of `owner`. The side refuses a Token-2022 mint that another program cannot
    /// move with no extra accounts, so the constructor needs the `token2022` feature.
    #[cfg(feature = "token2022")]
    #[inline]
    pub fn of(
        build: &Build<'_>,
        owner: &Address,
        mint: &crate::account::Loaded<crate::token::MintOrSol>,
    ) -> Result<Self, Stop<crate::refusal::common::Common>> {
        use crate::refusal::common::Common;
        use crate::token::MintOrSol;

        let Some(read) = MintOrSol::mint(mint)? else {
            let wrapped = WrappedSol::of(owner)?;

            return Ok(Self {
                mint: WRAPPED_SOL,
                token_program: TOKEN,
                decimals: intents_spec::values::mint::NATIVE_MINT_DECIMALS,
                owner_account: wrapped.account,
                holding: Holding::Sol(wrapped),
            });
        };

        if !crate::token2022::preconditions::moves_plainly(mint) {
            return Err(Common::UnsupportedMint.into());
        }

        let owner_account = build.associated_token_address(owner, mint.address(), &read.token_program)?;

        Ok(Self {
            mint: *mint.address(),
            token_program: read.token_program,
            decimals: read.decimals,
            owner_account,
            holding: Holding::Token,
        })
    }

    /// The mint that the program trades: wrapped SOL for SOL.
    pub fn mint(&self) -> &Address {
        &self.mint
    }

    pub fn token_program(&self) -> &Address {
        &self.token_program
    }

    pub fn decimals(&self) -> u8 {
        self.decimals
    }

    /// The owner's temporary wrapped SOL account for SOL, or its associated token account.
    pub fn owner_account(&self) -> &Address {
        &self.owner_account
    }

    pub fn holding(&self) -> &Holding {
        &self.holding
    }

    /// Whether the owner holds `amount` of the side: its lamports for SOL, with the rent of the
    /// wrapped SOL account, or the amount of `account`, its token account.
    pub fn check_pays(
        &self,
        account: &AccountView,
        owner: &Address,
        owner_lamports: u64,
        amount: u64,
    ) -> Result<(), Stop<Shortfall>> {
        let (held, needed) = match &self.holding {
            Holding::Sol(wrapped) => (owner_lamports, wrapped.lamports_needed(amount)?),
            Holding::Token => {
                let held = token_account_amount(account, owner, &self.mint, &self.token_program)?;

                (held.unwrap_or_default().raw(), amount)
            }
        };

        match (held >= amount, held >= needed) {
            (false, _) => Err(Stop::Refused(Shortfall::Balance)),
            (true, false) => Err(Stop::Refused(Shortfall::WrappedRent)),
            (true, true) => Ok(()),
        }
    }
}

impl Build<'_> {
    /// Opens the wrapped SOL account of a SOL side with `lamports`. A token side needs nothing before
    /// it pays.
    pub fn open_paying(&mut self, side: &Side, lamports: u64) -> Result<(), BuildError> {
        self.open_paying_holding(&side.holding, lamports)
    }

    /// [`Build::open_paying`] for a holding that a builder reads another way.
    pub fn open_paying_holding(&mut self, holding: &Holding, lamports: u64) -> Result<(), BuildError> {
        match holding {
            Holding::Sol(wrapped) => self.open_wrapped_sol(wrapped, lamports),
            Holding::Token => Ok(()),
        }
    }

    /// Opens the wrapped SOL account of a SOL side, or creates the owner's token account of a token
    /// side idempotently, so the side can receive. `account` is the owner's token account.
    pub fn open_receiving(
        &mut self,
        side: &Side,
        owner: &Address,
        account: &AccountView,
        owner_lamports: u64,
    ) -> Result<(), Stop<Shortfall>> {
        match &side.holding {
            Holding::Sol(wrapped) if owner_lamports < wrapped.lamports_needed(0)? => {
                Err(Stop::Refused(Shortfall::WrappedRent))
            }
            Holding::Sol(wrapped) => Ok(self.open_wrapped_sol(wrapped, 0)?),
            Holding::Token => {
                Ok(self.ensure_associated_token_account(account, owner, &side.mint, &side.token_program)?)
            }
        }
    }

    /// Closes the wrapped SOL account of each SOL holding, which returns its lamports to the owner.
    pub fn close_wrapped<'h>(&mut self, holdings: impl IntoIterator<Item = &'h Holding>) -> Result<(), BuildError> {
        holdings.into_iter().try_for_each(|holding| match holding {
            Holding::Sol(wrapped) => self.close_wrapped_sol(wrapped),
            Holding::Token => Ok(()),
        })
    }

    /// Moves `lamports` and the rent from the owner to the account, allocates it, and makes it the
    /// owner's wrapped SOL account. It holds `lamports` and whatever the address held before.
    pub fn open_wrapped_sol(&mut self, wrapped: &WrappedSol, lamports: u64) -> Result<(), BuildError> {
        self.transfer_lamports(&wrapped.owner, &wrapped.account, wrapped.lamports_needed(lamports)?)?;
        self.allocate_with_seed(&seeded(&wrapped.owner)?)?;

        let initialize = [&[INITIALIZE_ACCOUNT_3][..], wrapped.owner.as_ref()].concat();

        self.instruction(&TOKEN, &[Meta::writable(&wrapped.account), Meta::readonly(&WRAPPED_SOL)], &initialize)
    }

    /// Closes the account to its owner, which gets all its wrapped SOL and its rent as lamports.
    pub fn close_wrapped_sol(&mut self, wrapped: &WrappedSol) -> Result<(), BuildError> {
        let accounts = [Meta::writable(&wrapped.account), Meta::writable(&wrapped.owner), Meta::signer(&wrapped.owner)];

        self.instruction(&TOKEN, &accounts, &[CLOSE_ACCOUNT])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wrapped_sol_constant_is_its_address() {
        assert_eq!(WRAPPED_SOL, Address::from_str_const("So11111111111111111111111111111111111111112"));
    }
}
