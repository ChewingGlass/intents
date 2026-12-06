//! Which values the guards bound, and the least change that each may show. A value is guarded
//! when a postcondition bounds it and the span can change it.
//!
//! The span can change an account only when a built instruction names it writable, or when it is
//! the fee payer, which the runtime makes a writable signer everywhere. Those are the guarded
//! accounts. The rent payer may also spend up to the rent cap on new accounts, so its lamport bound
//! allows the cap. A payer that no postcondition bounds still has a lamport bound: the rent payer
//! loses at most the rent cap, and another fee payer loses nothing, because the runtime takes the fee
//! before the span.
//!
//! A frame guard needs no postcondition. A System account that exists before the span and signs in
//! it keeps the System program as its owner and keeps its data length, so the span cannot use the
//! key's signature to assign the account to another program or to allocate it. A program address
//! cannot sign a transaction, so an associated token account that someone funded before it exists
//! can still be created.

use alloc::vec::Vec;

use sdp_intents_engine::token::{
    is_blank_token_account, is_token_account, MINT, OWNER, TOKEN_2022_PROGRAM, TOKEN_PROGRAM,
};
use sdp_intents_engine::{associated_token_account, Condition, DeclaredKind, NamedAta, Payers};
use sdp_intents_spec::Address;

use crate::controlled::{
    authority_fields, declared_guards, names_authority, AuthorityField, DeclaredGuard, KeptAuthorities,
};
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
    pub(crate) declared: Vec<DeclaredGuard>,
    pub(crate) closed: Vec<ClosedGuard>,
}

/// A token account that a `closes` postcondition closes. It ends with no lamports, so it holds
/// nothing, and the lamport guard of its owner counts its lamports back.
pub(crate) struct ClosedGuard {
    pub(crate) address: Address,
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

/// An associated token account that the span creates, or that was blank before it, and that an
/// inflow must reach. It ends held by `owner` with no delegate and no close authority, so rule 3
/// holds for it as for an account that existed.
pub(crate) struct NewAccountGuard {
    pub(crate) address: Address,
    pub(crate) owner: Address,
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
    pub(crate) kinds: Vec<DeclaredKind<'g>>,
}

impl GuardInputs<'_> {
    pub(crate) fn guards(&self) -> Result<Guards, GuardError> {
        self.check_single_accounts()?;
        self.check_no_inflow_to_closed()?;
        self.check_refunds_guarded()?;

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
            .filter_map(|account| holding(account).map(|held| (account, held)))
            .filter(|(_, held)| !self.closes(held))
            .filter_map(|(account, held)| self.token_guard(&account.address, held).transpose())
            .collect::<Result<Vec<_>, _>>()?;
        let closed = self
            .accounts
            .iter()
            .filter(|account| holding(account).is_some_and(|held| self.closes(&held)))
            .map(|account| ClosedGuard { address: account.address })
            .collect();
        let new_accounts = self.new_account_guards()?;
        let frames = self.frame_guards()?;
        let fixed = self.fixed_owners();
        let authorities = self.authority_guards(&fixed);
        let declared = self.declared_guards(&fixed)?;

        Ok(Guards { lamports, tokens, new_accounts, frames, authorities, declared, closed })
    }

    /// The owners whose authorities rule 3 keeps: each signer input, and each owner that a
    /// `noAuthorityChange` names.
    fn fixed_owners(&self) -> Vec<Address> {
        self.conditions
            .iter()
            .filter_map(|condition| match *condition {
                Condition::NoAuthorityChange { owner } => Some(owner),
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::InvokesOnly
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. }
                | Condition::Closes { .. }
                | Condition::SetsAuthority { .. } => None,
            })
            .collect()
    }

    fn declared_guards(&self, fixed: &[Address]) -> Result<Vec<DeclaredGuard>, GuardError> {
        let passed: Vec<(Address, Address)> = self
            .conditions
            .iter()
            .filter_map(|condition| match *condition {
                Condition::SetsAuthority { account, to } => Some((account, to)),
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::NoAuthorityChange { .. }
                | Condition::InvokesOnly
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. }
                | Condition::Closes { .. } => None,
            })
            .collect();
        let kept = KeptAuthorities { owners: fixed, passed: &passed };

        self.accounts.iter().try_fold(Vec::new(), |mut guards, account| {
            guards.extend(declared_guards(account, &self.kinds, &kept)?);

            Ok(guards)
        })
    }

    fn authority_guards(&self, fixed: &[Address]) -> Vec<AuthorityGuard> {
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

    /// The least lamport change of `address`: the strictest bound of every SOL postcondition on it,
    /// or the payer's own bound when no postcondition bounds a payer.
    fn lamport_bound(&self, address: &Address) -> Result<Option<i128>, GuardError> {
        let stated = self.stated_lamport_bound(address)?;
        let payer = address == self.payers.rent || address == self.payers.fee;

        match (stated, payer) {
            (None, true) => Ok(Some(negate(u128::from(self.rent_allowance(address)))?)),
            (stated, _) => Ok(stated),
        }
    }

    fn rent_allowance(&self, address: &Address) -> u64 {
        if address == self.payers.rent {
            self.rent_cap
        } else {
            0
        }
    }

    /// The bound that the postconditions state, raised by the lamports of the token accounts of
    /// `address` that a `closes` postcondition closes, which must come back to it.
    fn stated_lamport_bound(&self, address: &Address) -> Result<Option<i128>, GuardError> {
        let reclaimed = self.reclaimed_lamports(address)?;
        let bound = self.postcondition_lamport_bound(address)?;

        match (bound, reclaimed) {
            (bound, 0) => Ok(bound),
            (bound, reclaimed) => {
                let base = bound.unwrap_or(negate(u128::from(self.rent_allowance(address)))?);

                Ok(Some(base.checked_add(i128::from(reclaimed)).ok_or(GuardError::Overflow)?))
            }
        }
    }

    /// The lamports before the span of the token accounts of `owner` that a `closes` postcondition
    /// closes.
    fn reclaimed_lamports(&self, owner: &Address) -> Result<u64, GuardError> {
        self.accounts
            .iter()
            .filter(|account| holding(account).is_some_and(|held| held.authority == *owner && self.closes(&held)))
            .try_fold(0u64, |sum, account| sum.checked_add(account.lamports).ok_or(GuardError::Overflow))
    }

    /// Whether a `closes` postcondition closes the token account that `held` describes.
    fn closes(&self, held: &Holding) -> bool {
        self.conditions.iter().any(
            |condition| matches!(*condition, Condition::Closes { from, mint } if from == held.authority && mint == held.mint),
        )
    }

    /// A closed account's lamports must return to its owner, which only a lamport guard on the owner
    /// checks. An owner that the span cannot change cannot receive them, so the plan fails.
    fn check_refunds_guarded(&self) -> Result<(), GuardError> {
        let unguarded =
            self.accounts.iter().filter_map(holding).any(|held| self.closes(&held) && !self.guarded(&held.authority));

        match unguarded {
            true => Err(GuardError::NoInflowAccount),
            false => Ok(()),
        }
    }

    /// A closed account holds nothing, so no inflow to the owner of a closed mint can hold.
    fn check_no_inflow_to_closed(&self) -> Result<(), GuardError> {
        let closed = |to: &Address, mint: &Address| {
            self.conditions.iter().any(|condition| matches!(*condition, Condition::Closes { from, mint: closed } if from == *to && closed == *mint))
        };
        let conflict = self.conditions.iter().any(
            |condition| matches!(*condition, Condition::Inflow { to, mint, min } if min > 0 && closed(&to, &mint)),
        );

        match conflict {
            true => Err(GuardError::InflowToClosed),
            false => Ok(()),
        }
    }

    fn postcondition_lamport_bound(&self, address: &Address) -> Result<Option<i128>, GuardError> {
        let allowance = self.rent_allowance(address);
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
                | Condition::NoDelegate { .. }
                | Condition::Closes { .. }
                | Condition::SetsAuthority { .. } => None,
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
                | Condition::NoDelegate { .. }
                | Condition::Closes { .. }
                | Condition::SetsAuthority { .. } => None,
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
                | Condition::NoDelegate { .. }
                | Condition::Closes { .. }
                | Condition::SetsAuthority { .. } => None,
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
                | Condition::NoDelegate { .. }
                | Condition::Closes { .. }
                | Condition::SetsAuthority { .. } => None,
            })
            .collect()
    }

    /// The implementation's own ATA of `owner` for `mint` when it names one. Otherwise the ATA of each token
    /// program, which costs two derivations in a program.
    fn new_account(&self, owner: &Address, mint: &Address, min: u128) -> Result<NewAccountGuard, GuardError> {
        let min = u64::try_from(min).map_err(|_| GuardError::Overflow)?;
        let created = |address: Option<Address>| {
            self.accounts.iter().find(|account| {
                Some(account.address) == address
                    && (account.data.is_empty() || is_blank_token_account(&account.owner, account.data))
            })
        };
        let named = self.named_atas.iter().find(|ata| ata.owner == *owner && ata.mint == *mint);

        if let Some(account) = named.and_then(|ata| created(Some(ata.address))) {
            return Ok(NewAccountGuard { address: account.address, owner: *owner, min });
        }

        let derived = |token_program: &Address| created(associated_token_account(owner, mint, token_program));
        let mut candidates = [derived(&TOKEN_PROGRAM), derived(&TOKEN_2022_PROGRAM)].into_iter().flatten();

        match (candidates.next(), candidates.next()) {
            (Some(account), None) => Ok(NewAccountGuard { address: account.address, owner: *owner, min }),
            _ => Err(GuardError::NoInflowAccount),
        }
    }

    /// An outflow or an inflow of a token is bounded on one account. A guard holds one account's
    /// change and does not sum the changes of several.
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
            | Condition::NoDelegate { .. }
            | Condition::Closes { .. }
            | Condition::SetsAuthority { .. } => false,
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

/// The mint and the owner of a token account. A blank account holds nothing, so it gets the
/// guards of an account that does not exist, which keeps a plan's guards when someone creates the
/// account after planning.
fn holding(account: &GuardedAccount<'_>) -> Option<Holding> {
    if !is_token_account(&account.owner, account.data) || is_blank_token_account(&account.owner, account.data) {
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
