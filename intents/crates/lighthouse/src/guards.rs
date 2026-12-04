//! Which values the assertions guard, and the least change that each may show. A value is guarded
//! when a postcondition bounds it and the span can change it.
//!
//! The span can change an account only when a built instruction names it writable, or when it is
//! the fee payer, which the runtime makes a writable signer everywhere. Those are the guarded
//! accounts. The rent payer may also spend up to the rent cap on new accounts, so its lamport bound
//! allows the cap.
//!
//! A frame guard needs no postcondition. A System account that exists before the span and signs in
//! it keeps the System program as its owner and keeps its data length, so the span cannot use the
//! key's signature to assign the account to another program or to allocate it. A program address
//! cannot sign a transaction, so an associated token account that someone funded before it exists
//! can still be created.

use alloc::vec::Vec;

use sdp_intents_engine::token::{
    is_token_account, wrapped_sol_owner, MINT, OWNER, TOKEN_2022_PROGRAM, TOKEN_PROGRAM, WRAPPED_SOL,
};
use sdp_intents_engine::{associated_token_account, Condition, NamedAta, Payers};
use sdp_intents_spec::Address;

use crate::controlled::{authority_fields, names_authority, AuthorityField};
use crate::GuardError;

/// The System program's address names SOL as a mint.
const SOL: Address = Address([0; 32]);
const SYSTEM_PROGRAM: Address = Address([0; 32]);

/// An account that the span can change, with its state before the span.
#[derive(Clone, Copy, Debug)]
pub struct GuardedAccount<'a> {
    pub address: Address,
    pub owner: Address,
    pub lamports: u64,
    pub data: &'a [u8],
}

/// The guarded values, in the order of the guarded accounts.
pub(crate) struct Guards {
    pub(crate) lamports: Vec<LamportGuard>,
    pub(crate) tokens: Vec<TokenGuard>,
    pub(crate) new_accounts: Vec<NewAccountGuard>,
    pub(crate) frames: Vec<FrameGuard>,
    pub(crate) authorities: Vec<AuthorityGuard>,
    /// The wrapped SOL accounts that count in their owner's SOL. Each must end with no lamports,
    /// so none survives the span without its authority guards.
    pub(crate) closed: Vec<Address>,
}

/// An account that is not a token account, whose authority fields hold an owner whose authorities
/// rule 3 keeps. Each field keeps its bytes.
pub(crate) struct AuthorityGuard {
    pub(crate) address: Address,
    pub(crate) fields: &'static [AuthorityField],
}

/// A System account that signs in the span, with its data length before the span.
pub(crate) struct FrameGuard {
    pub(crate) address: Address,
    pub(crate) data_len: u64,
}

pub(crate) struct LamportGuard {
    pub(crate) address: Address,
    pub(crate) min_change: i128,
}

/// A token account that existed before the span. `min_change` bounds its amount, and
/// `authorities_fixed` keeps its owner, delegate, and close authority. With `delegation`, the
/// delegate is the one that it names instead.
pub(crate) struct TokenGuard {
    pub(crate) address: Address,
    pub(crate) min_change: Option<i128>,
    pub(crate) authorities_fixed: bool,
    pub(crate) delegation: Option<Delegation>,
}

/// The delegate that a token account must name after the span, for at most `max`, or none.
#[derive(Clone, Copy)]
pub(crate) struct Delegation {
    pub(crate) to: Option<Address>,
    pub(crate) max: u64,
}

/// An associated token account that the span creates and that an inflow must reach.
pub(crate) struct NewAccountGuard {
    pub(crate) address: Address,
    pub(crate) min: u64,
}

/// What a token account holds, read from its data.
#[derive(Clone, Copy)]
struct Holding {
    mint: Address,
    authority: Address,
}

pub(crate) struct GuardInputs<'g> {
    pub(crate) conditions: Vec<Condition>,
    pub(crate) accounts: &'g [GuardedAccount<'g>],
    /// The associated token accounts that the implementation names, which need no derivation.
    pub(crate) named_atas: Vec<NamedAta>,
    pub(crate) payers: Payers<'g>,
    pub(crate) rent_cap: u64,
    /// The accounts that sign in the span.
    pub(crate) signers: &'g [Address],
}

impl GuardInputs<'_> {
    pub(crate) fn guards(&self) -> Result<Guards, GuardError> {
        self.check_single_accounts()?;

        let lamports = self
            .accounts
            .iter()
            .filter_map(|account| {
                self.lamport_bound(&account.address)
                    .map(|bound| bound.map(|min_change| LamportGuard { address: account.address, min_change }))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let tokens = self
            .accounts
            .iter()
            .filter(|account| !self.counts_as_sol(account))
            .filter_map(|account| holding(account).map(|held| self.token_guard(&account.address, held)))
            .filter_map(Result::transpose)
            .collect::<Result<Vec<_>, _>>()?;
        let new_accounts = self.new_account_guards()?;
        let frames = self.frame_guards()?;
        let authorities = self.authority_guards();
        let closed =
            self.accounts.iter().filter(|account| self.counts_as_sol(account)).map(|account| account.address).collect();

        Ok(Guards { lamports, tokens, new_accounts, frames, authorities, closed })
    }

    fn authority_guards(&self) -> Vec<AuthorityGuard> {
        let fixed: Vec<Address> = self
            .conditions
            .iter()
            .filter_map(|condition| match *condition {
                Condition::NoAuthorityChange { owner } => Some(owner),
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::InvokesOnly
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. } => None,
            })
            .collect();

        self.accounts
            .iter()
            .filter_map(|account| {
                let fields = authority_fields(account);
                let held = fixed.iter().any(|owner| names_authority(fields, account.data, owner));

                held.then_some(AuthorityGuard { address: account.address, fields })
            })
            .collect()
    }

    fn frame_guards(&self) -> Result<Vec<FrameGuard>, GuardError> {
        self.accounts
            .iter()
            .filter(|account| {
                account.owner == SYSTEM_PROGRAM && account.lamports > 0 && self.signers.contains(&account.address)
            })
            .map(|account| {
                let data_len = u64::try_from(account.data.len()).map_err(|_| GuardError::Overflow)?;

                Ok(FrameGuard { address: account.address, data_len })
            })
            .collect()
    }

    /// Whether `account` is a wrapped SOL account whose lamports count in its owner's SOL. It then
    /// needs no token or authority guard, and the span must close it to the owner.
    fn counts_as_sol(&self, account: &GuardedAccount<'_>) -> bool {
        wrapped_sol_owner(&account.owner, account.data).is_some_and(|owner| self.folds_wrapped_sol(&owner))
    }

    /// Whether `owner`'s wrapped SOL counts in its SOL: the owner is guarded, a postcondition bounds
    /// its SOL, and none names wrapped SOL of the owner as a token. An owner that the span does not
    /// name writable has no lamport guard, so its accounts keep their token guards.
    fn folds_wrapped_sol(&self, owner: &Address) -> bool {
        let bounds_sol = self.conditions.iter().any(|condition| match *condition {
            Condition::Outflow { from, mint, .. } => from == *owner && mint == SOL,
            Condition::Inflow { to, mint, .. } => to == *owner && mint == SOL,
            Condition::NoOtherOutflows { from } => from == *owner,
            Condition::NoAuthorityChange { .. }
            | Condition::InvokesOnly
            | Condition::Delegates { .. }
            | Condition::NoDelegate { .. } => false,
        });
        let names_wrapped_sol = self.conditions.iter().any(|condition| match *condition {
            Condition::Outflow { from: party, mint, .. }
            | Condition::Inflow { to: party, mint, .. }
            | Condition::Delegates { from: party, mint, .. }
            | Condition::NoDelegate { from: party, mint } => party == *owner && mint == WRAPPED_SOL,
            Condition::NoOtherOutflows { .. } | Condition::NoAuthorityChange { .. } | Condition::InvokesOnly => false,
        });

        self.guarded(owner) && bounds_sol && !names_wrapped_sol
    }

    /// The lamports that `owner`'s wrapped SOL accounts hold before the span, when they count in
    /// its SOL.
    fn wrapped_sol_lamports(&self, owner: &Address) -> Result<i128, GuardError> {
        self.accounts
            .iter()
            .filter(|account| {
                self.counts_as_sol(account) && wrapped_sol_owner(&account.owner, account.data) == Some(*owner)
            })
            .try_fold(0i128, |sum, account| sum.checked_add(i128::from(account.lamports)).ok_or(GuardError::Overflow))
    }

    /// The least lamport change of `address`: the strictest bound of every SOL postcondition on it,
    /// raised by what its folded wrapped SOL accounts held, which it must get back.
    fn lamport_bound(&self, address: &Address) -> Result<Option<i128>, GuardError> {
        let Some(bound) = self.sol_bound(address)? else { return Ok(None) };

        bound.checked_add(self.wrapped_sol_lamports(address)?).map(Some).ok_or(GuardError::Overflow)
    }

    fn sol_bound(&self, address: &Address) -> Result<Option<i128>, GuardError> {
        let allowance = if address == self.payers.rent { self.rent_cap } else { 0 };
        let sol_outflow = self.conditions.iter().any(|condition| is_outflow(condition, address, &SOL));

        self.conditions.iter().try_fold(None, |bound, condition| {
            let next = match *condition {
                Condition::Outflow { from, mint, max } if from == *address && mint == SOL => {
                    Some(negate(add(max, allowance)?)?)
                }
                Condition::NoOtherOutflows { from } if from == *address && !sol_outflow => {
                    Some(negate(u128::from(allowance))?)
                }
                Condition::Inflow { to, mint, min } if to == *address && mint == SOL => {
                    Some(signed(min)?.checked_sub(i128::from(allowance)).ok_or(GuardError::Overflow)?)
                }
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::NoAuthorityChange { .. }
                | Condition::InvokesOnly
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. } => None,
            };

            Ok(stricter(bound, next))
        })
    }

    fn token_guard(&self, address: &Address, held: Holding) -> Result<Option<TokenGuard>, GuardError> {
        let owner = &held.authority;
        let outflow = self.conditions.iter().any(|condition| is_outflow(condition, owner, &held.mint));

        let min_change = self.conditions.iter().try_fold(None, |bound, condition| {
            let next = match *condition {
                Condition::Outflow { from, mint, max } if from == *owner && mint == held.mint => Some(negate(max)?),
                Condition::NoOtherOutflows { from } if from == *owner && !outflow => Some(0),
                Condition::Inflow { to, mint, min } if to == *owner && mint == held.mint => Some(signed(min)?),
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::NoAuthorityChange { .. }
                | Condition::InvokesOnly
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. } => None,
            };

            Ok::<_, GuardError>(stricter(bound, next))
        })?;

        let authorities_fixed = self
            .conditions
            .iter()
            .any(|condition| matches!(condition, Condition::NoAuthorityChange { owner: fixed } if fixed == owner));

        let delegation = self
            .conditions
            .iter()
            .find_map(|condition| match *condition {
                Condition::Delegates { from, mint, to, max } if from == *owner && mint == held.mint => Some(
                    u64::try_from(max).map(|max| Delegation { to: Some(to), max }).map_err(|_| GuardError::Overflow),
                ),
                Condition::NoDelegate { from, mint } if from == *owner && mint == held.mint => {
                    Some(Ok(Delegation { to: None, max: 0 }))
                }
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::NoAuthorityChange { .. }
                | Condition::InvokesOnly
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. } => None,
            })
            .transpose()?;

        Ok((min_change.is_some() || authorities_fixed || delegation.is_some()).then_some(TokenGuard {
            address: *address,
            min_change,
            authorities_fixed,
            delegation,
        }))
    }

    /// A token inflow to an owner with no token account of the mint before the span must reach the
    /// owner's associated token account, which the span creates.
    fn new_account_guards(&self) -> Result<Vec<NewAccountGuard>, GuardError> {
        self.conditions
            .iter()
            .filter_map(|condition| match *condition {
                Condition::Inflow { to, mint, min } if mint != SOL && min > 0 && self.holdings(&to, &mint) == 0 => {
                    Some(self.new_account(&to, &mint, min))
                }
                Condition::Inflow { to, mint: SOL, min } if min > 0 && !self.guarded(&to) => {
                    Some(Err(GuardError::NoInflowAccount))
                }
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::NoAuthorityChange { .. }
                | Condition::InvokesOnly
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. } => None,
            })
            .collect()
    }

    /// The implementation's own ATA of `owner` for `mint` when it names one. Otherwise the ATA of each token
    /// program, which costs two derivations in a program.
    fn new_account(&self, owner: &Address, mint: &Address, min: u128) -> Result<NewAccountGuard, GuardError> {
        let min = u64::try_from(min).map_err(|_| GuardError::Overflow)?;
        let created = |address: Option<Address>| {
            self.accounts.iter().find(|account| Some(account.address) == address && account.data.is_empty())
        };
        let named = self.named_atas.iter().find(|ata| ata.owner == *owner && ata.mint == *mint);

        if let Some(account) = named.and_then(|ata| created(Some(ata.address))) {
            return Ok(NewAccountGuard { address: account.address, min });
        }

        let derived = |token_program: &Address| created(associated_token_account(owner, mint, token_program));
        let mut candidates = [derived(&TOKEN_PROGRAM), derived(&TOKEN_2022_PROGRAM)].into_iter().flatten();

        match (candidates.next(), candidates.next()) {
            (Some(account), None) => Ok(NewAccountGuard { address: account.address, min }),
            _ => Err(GuardError::NoInflowAccount),
        }
    }

    /// An outflow or an inflow of a token is bounded on one account, because Lighthouse cannot
    /// sum the changes of several.
    fn check_single_accounts(&self) -> Result<(), GuardError> {
        let several = self.conditions.iter().any(|condition| match *condition {
            Condition::Outflow { from, mint, .. } if mint != SOL => self.holdings(&from, &mint) > 1,
            Condition::Inflow { to, mint, .. } if mint != SOL => self.holdings(&to, &mint) > 1,
            Condition::Outflow { .. }
            | Condition::Inflow { .. }
            | Condition::NoOtherOutflows { .. }
            | Condition::NoAuthorityChange { .. }
            | Condition::InvokesOnly
            | Condition::Delegates { .. }
            | Condition::NoDelegate { .. } => false,
        });

        if several {
            return Err(GuardError::SeveralAccounts);
        }

        Ok(())
    }

    fn holdings(&self, owner: &Address, mint: &Address) -> usize {
        self.accounts.iter().filter_map(holding).filter(|held| held.authority == *owner && held.mint == *mint).count()
    }

    fn guarded(&self, address: &Address) -> bool {
        self.accounts.iter().any(|account| account.address == *address)
    }
}

/// The mint and the owner of a token account.
fn holding(account: &GuardedAccount<'_>) -> Option<Holding> {
    if !is_token_account(&account.owner, account.data) {
        return None;
    }

    let address = |field: core::ops::Range<usize>| account.data.get(field)?.try_into().ok().map(Address);

    Some(Holding { mint: address(MINT)?, authority: address(OWNER)? })
}

fn is_outflow(condition: &Condition, address: &Address, of: &Address) -> bool {
    matches!(condition, Condition::Outflow { from, mint, .. } if from == address && mint == of)
}

/// Every bound must hold, so the strictest is the greatest.
fn stricter(bound: Option<i128>, next: Option<i128>) -> Option<i128> {
    match (bound, next) {
        (Some(bound), Some(next)) => Some(bound.max(next)),
        (bound, next) => bound.or(next),
    }
}

fn add(value: u128, allowance: u64) -> Result<u128, GuardError> {
    value.checked_add(u128::from(allowance)).ok_or(GuardError::Overflow)
}

fn signed(value: u128) -> Result<i128, GuardError> {
    i128::try_from(value).map_err(|_| GuardError::Overflow)
}

fn negate(value: u128) -> Result<i128, GuardError> {
    signed(value)?.checked_neg().ok_or(GuardError::Overflow)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    const OWNER_KEY: Address = Address([1; 32]);
    const PAYER: Address = Address([2; 32]);
    const WRAPPED: Address = Address([3; 32]);
    const WRAPPED_LAMPORTS: u64 = 2_039_285;

    fn wrapped_sol_account() -> Vec<u8> {
        [&WRAPPED_SOL.0[..], &OWNER_KEY.0, &5u64.to_le_bytes(), &[0; 165 - 72]].concat()
    }

    fn guards(conditions: Vec<Condition>, wrapped: &[u8]) -> Result<Guards, GuardError> {
        let accounts = [
            GuardedAccount { address: OWNER_KEY, owner: SYSTEM_PROGRAM, lamports: 10, data: &[] },
            GuardedAccount { address: WRAPPED, owner: TOKEN_PROGRAM, lamports: WRAPPED_LAMPORTS, data: wrapped },
        ];
        let inputs = GuardInputs {
            conditions,
            accounts: &accounts,
            named_atas: Vec::new(),
            payers: Payers { fee: &PAYER, rent: &PAYER },
            rent_cap: 0,
            signers: &[],
        };

        inputs.guards()
    }

    #[test]
    fn a_wrapped_sol_account_counts_in_the_sol_of_its_owner_and_must_close() {
        let wrapped = wrapped_sol_account();
        let conditions = vec![Condition::Outflow { from: OWNER_KEY, mint: SOL, max: 100 }];

        let built = guards(conditions, &wrapped).unwrap();

        assert!(built.tokens.is_empty());
        assert_eq!(built.closed, [WRAPPED]);
        assert_eq!(built.lamports.len(), 1);
        assert_eq!(built.lamports[0].min_change, i128::from(WRAPPED_LAMPORTS) - 100);
    }

    #[test]
    fn an_intent_that_names_wrapped_sol_as_a_token_keeps_its_token_guard() {
        let wrapped = wrapped_sol_account();
        let conditions = vec![
            Condition::Outflow { from: OWNER_KEY, mint: WRAPPED_SOL, max: 5 },
            Condition::NoOtherOutflows { from: OWNER_KEY },
        ];

        let built = guards(conditions, &wrapped).unwrap();

        assert!(built.closed.is_empty());
        assert_eq!(built.tokens.len(), 1);
        assert_eq!(built.tokens[0].min_change, Some(-5));
        assert_eq!(built.lamports[0].min_change, 0);
    }
}
