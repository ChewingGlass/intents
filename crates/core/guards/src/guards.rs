//! Which values the guards bound, and the least change that each may show. A value is guarded
//! when a postcondition bounds it and the span can change it.
//!
//! The span can change an account only when a built instruction names it writable
//! ([`crate::guarded_addresses`]). Those are the guarded accounts. The fee payer is one only where an
//! instruction names it writable. The rent payer may also spend up to the rent cap on new accounts,
//! so its lamport bound allows the cap. A guarded payer that no postcondition bounds still has a
//! lamport bound: the rent payer loses at most the rent cap, and another fee payer loses nothing,
//! because the runtime takes the fee before the span.
//!
//! A frame guard needs no postcondition. A System account that signs in the span keeps the System
//! program as its owner and keeps its data length, at any balance. So the span cannot use the key's
//! signature to assign the account to another program or to allocate it. Only a signer input that the
//! interface declares a new account has no frame. A program address cannot sign a transaction, so an
//! associated token account that someone funded before it exists can still be created.

use alloc::vec::Vec;

use core::ops::Range;

use intents_engine::token::{is_blank_token_account, TokenAccount, TokenIdentity, TokenProgram, CLOSE_AUTHORITY};
use intents_engine::{associated_token_account, Condition, DeclaredKind, Payers, Recipe};
use intents_spec::{Address, Movement};

use crate::controlled::{declared_ranges, kept_ranges};
use crate::coverage::{CoverageGuard, RemoteBuild};
use crate::delegation::{delegation_rules, DelegationRule};
use crate::kinds::AccountState;
use crate::snapshot::{kept, Check, Snapshot};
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

/// Which guards a snapshot holds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Every guard, which `execute` evaluates.
    Every,
    /// The guards of rule 3 alone: the authorities of each native kind, the supply of each mint of
    /// a kept key, and the accounts that held nothing. A token guard keeps the identity and the
    /// authorities and bounds no amount. Only the planner evaluates it.
    #[cfg(not(target_os = "solana"))]
    Authorities,
}

/// What a token guard keeps of the account's authorities.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenAuthorities {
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
    /// The signer inputs, whose authorities rule 3 keeps.
    pub(crate) owners: Vec<Address>,
    pub(crate) remote: Option<RemoteBuild>,
    pub(crate) accounts: &'g [GuardedAccount<'g>],
    /// The mint and owner of each account of `accounts` that is a token account, in the same order.
    pub(crate) held: Vec<Option<TokenIdentity>>,
    /// The recipe, whose named associated token accounts need no derivation.
    pub(crate) recipe: Option<&'g Recipe<'g>>,
    pub(crate) payers: Payers<'g>,
    pub(crate) rent_cap: u64,
    /// The accounts that sign in the span, without the declared new accounts.
    pub(crate) framed: Vec<Address>,
    pub(crate) kinds: Vec<DeclaredKind<'g>>,
}

impl GuardInputs<'_> {
    /// The snapshot of the guards in `scope`, with the values of the accounts before the span.
    pub(crate) fn snapshot(&self, scope: Scope) -> Result<Snapshot, GuardError> {
        let new_accounts = match scope {
            Scope::Every => {
                self.check_single_accounts()?;
                self.check_no_inflow_to_closed()?;
                self.check_refunds_guarded()?;
                self.new_account_guards()?
            }
            // An inflow that no account can receive leaves its new account to the fresh account guard.
            #[cfg(not(target_os = "solana"))]
            Scope::Authorities => self.new_account_guards().unwrap_or_default(),
        };

        let states = self.states();
        let delegations = delegation_rules(&self.conditions)?;
        let mut snapshot = Snapshot::new(self.owners.clone(), delegations.clone(), self.accounts)?;

        if scope == Scope::Every {
            self.write_lamport_guards(&mut snapshot, &states)?;
            self.write_value_guards(&mut snapshot, &new_accounts)?;
        }

        self.write_token_guards(&mut snapshot, &delegations, scope)?;
        self.write_authority_guards(&mut snapshot, &states)?;
        self.write_supply_guards(&mut snapshot, &states)?;
        self.write_fresh_guards(&mut snapshot, &states, &new_accounts)?;
        self.write_coverage(&mut snapshot)?;

        Ok(snapshot)
    }

    /// The guards that only [`Scope::Every`] holds: a closed account's lamports, an inflow's new
    /// account, a signing System account's frame, and each declared authority of a kept key.
    fn write_value_guards(&self, snapshot: &mut Snapshot, new_accounts: &[NewAccountGuard]) -> Result<(), GuardError> {
        for (account, _) in self.accounts.iter().zip(&self.held).filter(|(_, held)| self.closed_by_condition(**held)) {
            snapshot.push(&account.address, Check::NoLamports)?;
        }

        for guard in new_accounts {
            snapshot.push(&guard.address, Check::NewTokenAccount { min: guard.min, identity: guard.identity })?;
        }

        for account in self.frame_accounts() {
            let data_len = u64::try_from(account.data.len()).map_err(|_| GuardError::Overflow)?;
            snapshot.push(&account.address, Check::SystemFrame { data_len })?;
        }

        for account in self.accounts {
            for range in declared_ranges(account, &self.kinds, &self.owners)? {
                snapshot.push(&account.address, Check::Bytes { offset: range.start, bytes: kept(account, &range)? })?;
            }
        }

        Ok(())
    }

    fn write_coverage(&self, snapshot: &mut Snapshot) -> Result<(), GuardError> {
        let Some(build) = self.remote else {
            return Ok(());
        };

        for account in self.accounts {
            match CoverageGuard::for_remote(account, &self.kinds, build)? {
                CoverageGuard::Covered(check) => snapshot.push(&account.address, check)?,
                CoverageGuard::Unguarded(_) => {}
            }
        }

        Ok(())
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

    /// Whether `held` names a token account that a `closes` postcondition closes.
    pub(crate) fn closed_by_condition(&self, held: Option<TokenIdentity>) -> bool {
        self.closes_any() && held.is_some_and(|held| self.closes(&held))
    }

    /// Whether any `closes` postcondition holds, which spares a scan of the accounts when none does.
    pub(crate) fn closes_any(&self) -> bool {
        self.conditions.iter().any(|condition| condition.closes().is_some())
    }

    /// The kept authority fields of each account that is not a token account.
    fn write_authority_guards(&self, snapshot: &mut Snapshot, states: &[AccountState]) -> Result<(), GuardError> {
        for (account, state) in self.accounts.iter().zip(states) {
            for range in kept_ranges(*state, account, &self.owners)? {
                snapshot
                    .push(&account.address, Check::TokenBytes { offset: range.start, bytes: kept(account, &range)? })?;
            }
        }

        Ok(())
    }

    fn frame_accounts(&self) -> impl Iterator<Item = &GuardedAccount<'_>> {
        self.accounts.iter().filter(|account| account.owner == SYSTEM_PROGRAM && self.framed.contains(&account.address))
    }

    /// Whether a `closes` postcondition closes the token account that `held` describes.
    pub(crate) fn closes(&self, held: &TokenIdentity) -> bool {
        self.conditions
            .iter()
            .filter_map(Condition::closes)
            .any(|closed| closed.owner == held.authority && closed.mint == held.mint)
    }

    /// A closed account's lamports must return to its owner, which only a lamport guard on the owner
    /// checks. An owner that the span cannot change cannot receive them, so the plan fails.
    fn check_refunds_guarded(&self) -> Result<(), GuardError> {
        let unguarded = self.held.iter().flatten().any(|held| self.closes(held) && !self.guarded(&held.authority));

        match unguarded {
            true => Err(GuardError::NoInflowAccount),
            false => Ok(()),
        }
    }

    /// A closed account holds nothing, so no inflow to the owner of a closed mint can hold.
    fn check_no_inflow_to_closed(&self) -> Result<(), GuardError> {
        let closed = |inflow: &Movement<Address, u128>| {
            self.conditions
                .iter()
                .filter_map(Condition::closes)
                .any(|closed| closed.owner == inflow.owner && closed.mint == inflow.mint)
        };
        let conflict =
            self.conditions.iter().filter_map(Condition::inflow).any(|inflow| inflow.amount > 0 && closed(&inflow));

        match conflict {
            true => Err(GuardError::InflowToClosed),
            false => Ok(()),
        }
    }

    fn write_token_guards(
        &self,
        snapshot: &mut Snapshot,
        delegations: &[DelegationRule],
        scope: Scope,
    ) -> Result<(), GuardError> {
        for (account, held) in self.accounts.iter().zip(&self.held) {
            if let Some(identity) = held.filter(|identity| !self.closes(identity)) {
                self.write_token_guard(snapshot, account, identity, delegations, scope)?;
            }
        }

        Ok(())
    }

    /// The identity and the amount of a token account, and the authorities of a kept owner. A
    /// delegation rule replaces the kept delegate with the rule.
    fn write_token_guard(
        &self,
        snapshot: &mut Snapshot,
        account: &GuardedAccount<'_>,
        identity: TokenIdentity,
        delegations: &[DelegationRule],
        scope: Scope,
    ) -> Result<(), GuardError> {
        let min_change = self.token_bound(&identity)?;
        let delegation = delegations.iter().any(|rule| rule.matches(identity));
        let authorities = match (self.owners.contains(&identity.authority), delegation) {
            (false, _) => TokenAuthorities::Unrestricted,
            (true, false) => TokenAuthorities::Preserved,
            (true, true) => TokenAuthorities::DelegationSpecified,
        };

        if min_change.is_none() && authorities == TokenAuthorities::Unrestricted && !delegation {
            return Ok(());
        }

        let token = account.token().ok_or(GuardError::Violated)?;
        let floor = match (scope, min_change) {
            (Scope::Every, Some(change)) => {
                let amount = token.balance().ok_or(GuardError::Violated)?;

                i128::from(amount).checked_add(change).ok_or(GuardError::Overflow)?
            }
            (Scope::Every, None) => 0,
            #[cfg(not(target_os = "solana"))]
            (Scope::Authorities, _) => 0,
        };
        snapshot.push(&account.address, Check::TokenHolding { identity, floor })?;

        match authorities {
            TokenAuthorities::Unrestricted => return Ok(()),
            TokenAuthorities::Preserved => {
                let before = token.delegation().ok_or(GuardError::Violated)?;
                snapshot.push(&account.address, Check::DelegateWithin { before })?;
            }
            TokenAuthorities::DelegationSpecified => {}
        }

        let close = field(CLOSE_AUTHORITY)?;

        snapshot.push(&account.address, Check::TokenBytes { offset: close.start, bytes: kept(account, &close)? })
    }

    /// The least change of the amount of a token account with `identity`, from the token
    /// postconditions on its owner and mint.
    fn token_bound(&self, identity: &TokenIdentity) -> Result<Option<i128>, GuardError> {
        let owner = &identity.authority;
        let outflow = self.conditions.iter().any(|condition| is_outflow(condition, owner, &identity.mint));
        let bounds = |movement: &Movement<Address, u128>| movement.owner == *owner && movement.mint == identity.mint;

        self.conditions.iter().try_fold(None, |bound, condition| {
            let spend = condition.outflow().filter(bounds).map(|outflow| negate(outflow.amount)).transpose()?;
            let kept = condition.no_other_outflows().filter(|from| from == owner && !outflow).map(|_| 0);
            let receive = condition.inflow().filter(bounds).map(|inflow| signed(inflow.amount)).transpose()?;

            Ok(stricter(bound, spend.or(kept).or(receive)))
        })
    }

    /// A token inflow to an owner with no token account of the mint before the span must reach the
    /// owner's associated token account, which the span creates.
    fn new_account_guards(&self) -> Result<Vec<NewAccountGuard>, GuardError> {
        self.conditions
            .iter()
            .filter_map(Condition::inflow)
            .filter(|inflow| inflow.amount > 0)
            .filter_map(|Movement { owner, mint, amount }| match mint == SOL {
                false if self.holdings(&owner, &mint) == 0 => Some(self.new_account(&owner, &mint, amount)),
                true if !self.guarded(&owner) => Some(Err(GuardError::NoInflowAccount)),
                false | true => None,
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
        let mut named = self.recipe.into_iter().flat_map(Recipe::associated_token_accounts);
        let named = named.find(|ata| ata.owner == *owner && ata.mint == *mint);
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
        let several = self
            .conditions
            .iter()
            .filter_map(|condition| condition.outflow().or(condition.inflow()))
            .any(|movement| movement.mint != SOL && self.holdings(&movement.owner, &movement.mint) > 1);

        if several {
            return Err(GuardError::SeveralAccounts);
        }

        Ok(())
    }

    fn holdings(&self, owner: &Address, mint: &Address) -> usize {
        self.held.iter().flatten().filter(|held| held.authority == *owner && held.mint == *mint).count()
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
    condition.outflow().is_some_and(|outflow| outflow.owner == *address && outflow.mint == *of)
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

/// A token account field's byte range, which `intents_spec::chain::token` keeps below 165.
pub(crate) fn field(range: Range<usize>) -> Result<Range<u16>, GuardError> {
    let offset = |at: usize| u16::try_from(at).map_err(|_| GuardError::Overflow);

    Ok(offset(range.start)?..offset(range.end)?)
}

pub(crate) fn negate(value: u128) -> Result<i128, GuardError> {
    signed(value)?.checked_neg().ok_or(GuardError::Overflow)
}
