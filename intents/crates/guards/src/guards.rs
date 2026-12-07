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

use sdp_intents_engine::token::{is_blank_token_account, TokenAccount, TokenIdentity, TokenProgram};
use sdp_intents_engine::{associated_token_account, Condition, DeclaredKind, NamedAta, Payers};
use sdp_intents_spec::Address;

use crate::controlled::{declared_guards, kept_ranges, DeclaredGuard, KeptAuthorities};
use crate::coverage::{CoverageGuard, RemoteBuild};
use crate::delegation::{delegation_rules, DelegationRule};
use crate::fresh::{FreshGuard, SupplyGuard};
use crate::kinds::AccountState;
use crate::GuardError;

/// The System program's address names SOL as a mint.
pub(crate) const SOL: Address = Address([0; 32]);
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
    /// The owners whose authorities rule 3 keeps, which every fresh account guard reads.
    pub(crate) owners: Vec<Address>,
    pub(crate) delegations: Vec<DelegationRule>,
    pub(crate) lamports: Vec<LamportGuard>,
    pub(crate) tokens: Vec<TokenGuard>,
    pub(crate) new_accounts: Vec<NewAccountGuard>,
    pub(crate) frames: Vec<FrameGuard>,
    pub(crate) authorities: Vec<AuthorityGuard>,
    pub(crate) declared: Vec<DeclaredGuard>,
    pub(crate) closed: Vec<ClosedGuard>,
    pub(crate) supplies: Vec<SupplyGuard>,
    pub(crate) fresh: Vec<FreshGuard>,
    pub(crate) coverage: Vec<CoverageGuard>,
}

/// A token account that a `closes` postcondition closes. It ends with no lamports, so it holds
/// nothing, and the lamport guard of its owner counts its lamports back.
pub(crate) struct ClosedGuard {
    pub(crate) address: Address,
}

/// An account that is not a token account, whose authority fields hold an owner whose authorities
/// rule 3 keeps. Each range keeps its bytes.
pub(crate) struct AuthorityGuard {
    pub(crate) address: Address,
    pub(crate) kept: Vec<core::ops::Range<u16>>,
}

/// A System account that signs in the span, with its data length before the span.
pub(crate) struct FrameGuard {
    pub(crate) address: Address,
    pub(crate) data_len: u64,
}

/// A floor on the SOL of `members`, the change of their sum. One member is an account's own
/// lamports. Several are a key's SOL: its own account and the accounts whose lamports it can take.
pub(crate) struct LamportGuard {
    pub(crate) members: Vec<Address>,
    pub(crate) min_change: i128,
}

pub(crate) struct TokenGuard {
    pub(crate) address: Address,
    pub(crate) identity: TokenIdentity,
    pub(crate) min_change: Option<i128>,
    pub(crate) authorities: TokenAuthorities,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenAuthorities {
    Unrestricted,
    Preserved,
    DelegationSpecified,
}

pub(crate) struct NewAccountGuard {
    pub(crate) address: Address,
    pub(crate) identity: TokenIdentity,
    pub(crate) min: u64,
}

pub(crate) struct GuardInputs<'g> {
    pub(crate) conditions: Vec<Condition>,
    pub(crate) remote: Option<RemoteBuild>,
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

        let states = self.states();
        let fixed = self.fixed_owners();
        let lamports = self.lamport_guards(&states)?;
        let delegations = delegation_rules(&self.conditions)?;
        let tokens = self.token_guards(&fixed, &delegations)?;
        let closed = self
            .accounts
            .iter()
            .filter(|account| self.closed_by_condition(account))
            .map(|account| ClosedGuard { address: account.address })
            .collect();
        let new_accounts = self.new_account_guards()?;
        let frames = self.frame_guards()?;
        let authorities = self.authority_guards_of(&states, &fixed)?;
        let declared = self.declared_guards(&fixed)?;
        let supplies = self.supply_guards(&states, &fixed)?;
        let fresh = self.fresh_guards(&states, &fixed, &new_accounts)?;

        Ok(Guards {
            delegations,
            owners: fixed,
            lamports,
            tokens,
            new_accounts,
            frames,
            authorities,
            declared,
            closed,
            supplies,
            fresh,
            coverage: self.coverage()?,
        })
    }

    /// The guards of rule 3 alone: the authorities of each native kind, the supply of each mint of a
    /// kept key, and the accounts that held nothing. An inflow that no account can receive leaves
    /// its new account to the fresh account guard.
    pub(crate) fn authority_guards(&self) -> Result<Guards, GuardError> {
        let states = self.states();
        let fixed = self.fixed_owners();
        let new_accounts = self.new_account_guards().unwrap_or_default();
        let delegations = delegation_rules(&self.conditions)?;
        let tokens = self
            .token_guards(&fixed, &delegations)?
            .into_iter()
            .map(|guard| TokenGuard { min_change: None, ..guard })
            .collect();

        Ok(Guards {
            delegations,
            lamports: Vec::new(),
            tokens,
            new_accounts: Vec::new(),
            frames: Vec::new(),
            authorities: self.authority_guards_of(&states, &fixed)?,
            declared: Vec::new(),
            closed: Vec::new(),
            supplies: self.supply_guards(&states, &fixed)?,
            fresh: self.fresh_guards(&states, &fixed, &new_accounts)?,
            owners: fixed,
            coverage: self.coverage()?,
        })
    }

    fn coverage(&self) -> Result<Vec<CoverageGuard>, GuardError> {
        let Some(build) = self.remote else {
            return Ok(Vec::new());
        };

        self.accounts.iter().map(|account| CoverageGuard::for_remote(account, &self.kinds, build)).collect()
    }

    /// The state of each guarded account before the span, in order.
    pub(crate) fn states(&self) -> Vec<AccountState> {
        self.accounts
            .iter()
            .map(|account| {
                let declared = self.kinds.iter().any(|kind| kind.matches(&account.owner, account.data));

                AccountState::of(account, declared)
            })
            .collect()
    }

    /// Whether `account` is a token account that a `closes` postcondition closes.
    pub(crate) fn closed_by_condition(&self, account: &GuardedAccount<'_>) -> bool {
        self.closes_any() && holding(account).is_some_and(|held| self.closes(&held))
    }

    /// Whether any `closes` postcondition holds, which spares a scan of the accounts when none does.
    pub(crate) fn closes_any(&self) -> bool {
        self.conditions.iter().any(|condition| matches!(condition, Condition::Closes { .. }))
    }

    /// The owners whose authorities rule 3 keeps: each signer input, and each owner that a
    /// `noAuthorityChange` names.
    pub(crate) fn fixed_owners(&self) -> Vec<Address> {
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

    fn authority_guards_of(
        &self,
        states: &[AccountState],
        fixed: &[Address],
    ) -> Result<Vec<AuthorityGuard>, GuardError> {
        self.accounts.iter().zip(states).try_fold(Vec::new(), |mut guards, (account, state)| {
            let kept = kept_ranges(*state, account, fixed)?;

            if !kept.is_empty() {
                guards.push(AuthorityGuard { address: account.address, kept });
            }

            Ok(guards)
        })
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

    /// Whether a `closes` postcondition closes the token account that `held` describes.
    pub(crate) fn closes(&self, held: &TokenIdentity) -> bool {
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

    fn token_guards(&self, fixed: &[Address], delegations: &[DelegationRule]) -> Result<Vec<TokenGuard>, GuardError> {
        self.accounts
            .iter()
            .filter_map(|account| holding(account).map(|identity| (account, identity)))
            .filter(|(_, identity)| !self.closes(identity))
            .filter_map(|(account, identity)| {
                self.token_guard(account.address, identity, fixed, delegations).transpose()
            })
            .collect()
    }

    fn token_guard(
        &self,
        address: Address,
        identity: TokenIdentity,
        fixed: &[Address],
        delegations: &[DelegationRule],
    ) -> Result<Option<TokenGuard>, GuardError> {
        let owner = &identity.authority;
        let outflow = self.conditions.iter().any(|condition| is_outflow(condition, owner, &identity.mint));

        let min_change = self.conditions.iter().try_fold(None, |bound, condition| {
            let next = match *condition {
                Condition::Outflow { from, mint, max } if from == *owner && mint == identity.mint => Some(negate(max)?),
                Condition::NoOtherOutflows { from } if from == *owner && !outflow => Some(0),
                Condition::Inflow { to, mint, min } if to == *owner && mint == identity.mint => Some(signed(min)?),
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

        let delegation = delegations.iter().any(|rule| rule.matches(identity));
        let authorities = match (fixed.contains(owner), delegation) {
            (false, _) => TokenAuthorities::Unrestricted,
            (true, false) => TokenAuthorities::Preserved,
            (true, true) => TokenAuthorities::DelegationSpecified,
        };

        Ok((min_change.is_some() || authorities != TokenAuthorities::Unrestricted || delegation)
            .then_some(TokenGuard { address, identity, min_change, authorities }))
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
        let guard = |address, program| NewAccountGuard {
            address,
            identity: TokenIdentity { program, mint: *mint, authority: *owner },
            min,
        };

        if let Some(ata) = named.filter(|ata| created(Some(ata.address)).is_some()) {
            let program = TokenProgram::from_address(&ata.token_program).ok_or(GuardError::NoInflowAccount)?;

            return Ok(guard(ata.address, program));
        }

        let derived = |program: TokenProgram| {
            let account = created(associated_token_account(owner, mint, &program.address()))?;

            Some(guard(account.address, program))
        };
        let mut candidates = [TokenProgram::Spl, TokenProgram::Token2022].into_iter().filter_map(derived);

        match (candidates.next(), candidates.next()) {
            (Some(account), None) => Ok(account),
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

    pub(crate) fn guarded(&self, address: &Address) -> bool {
        self.accounts.iter().any(|account| account.address == *address)
    }
}

/// The mint and the owner of a token account. A blank account holds nothing, so it gets the
/// guards of an account that does not exist, which keeps a plan's guards when someone creates the
/// account after planning.
pub(crate) fn holding(account: &GuardedAccount<'_>) -> Option<TokenIdentity> {
    if is_blank_token_account(&account.owner, account.data) {
        return None;
    }

    account.token()?.identity()
}

impl<'a> GuardedAccount<'a> {
    pub(crate) fn closed(self) -> bool {
        self.lamports == 0 || (self.owner == SYSTEM_PROGRAM && self.data.is_empty())
    }

    pub(crate) fn token(self) -> Option<TokenAccount<'a>> {
        if self.closed() {
            return None;
        }

        TokenAccount::parse(&self.owner, self.data)
    }
}

pub(crate) fn is_outflow(condition: &Condition, address: &Address, of: &Address) -> bool {
    matches!(condition, Condition::Outflow { from, mint, .. } if from == address && mint == of)
}

/// Every bound must hold, so the strictest is the greatest.
pub(crate) fn stricter(bound: Option<i128>, next: Option<i128>) -> Option<i128> {
    match (bound, next) {
        (Some(bound), Some(next)) => Some(bound.max(next)),
        (bound, next) => bound.or(next),
    }
}

pub(crate) fn add(value: u128, allowance: u64) -> Result<u128, GuardError> {
    value.checked_add(u128::from(allowance)).ok_or(GuardError::Overflow)
}

pub(crate) fn signed(value: u128) -> Result<i128, GuardError> {
    i128::try_from(value).map_err(|_| GuardError::Overflow)
}

pub(crate) fn negate(value: u128) -> Result<i128, GuardError> {
    signed(value)?.checked_neg().ok_or(GuardError::Overflow)
}
