//! Which values the guards bound, and the least change that each may show. A value is guarded
//! when a postcondition bounds it and the span can change it.
//!
//! The span can change an account only when a built instruction names it writable
//! ([`crate::guarded_accounts`]). Those are the guarded accounts. The fee payer is one only where an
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
//!
//! The snapshot reads each guarded account once and writes all of its checks in one place. It reads
//! the postconditions by reference. A plan with two faults fails with the error of either one.

use alloc::boxed::Box;
use alloc::vec::Vec;

use core::ops::Range;

use intents_engine::token::{
    is_blank_token_account, TokenAccount, TokenIdentity, TokenProgram, CLOSE_AUTHORITY, MINT, OWNER,
};
use intents_engine::{associated_token_account, Condition, DeclaredKind, Payers, Recipe};
use intents_spec::{Address, Holding, Movement};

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
    pub address: &'a Address,
    pub owner: &'a Address,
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

pub(crate) struct NewAccountGuard {
    pub(crate) address: Address,
    pub(crate) identity: TokenIdentity,
    pub(crate) min: u64,
}

pub(crate) struct GuardInputs<'g> {
    pub(crate) conditions: Vec<Condition<'g>>,
    /// The keys whose authorities rule 3 keeps: the signer inputs, and after [`Self::measure_payers`]
    /// the payers.
    pub(crate) owners: Vec<Address>,
    pub(crate) remote: Option<RemoteBuild>,
    pub(crate) accounts: &'g [GuardedAccount<'g>],
    /// The recipe, whose named associated token accounts need no derivation.
    pub(crate) recipe: Option<&'g Recipe<'g>>,
    pub(crate) payers: Payers<'g>,
    pub(crate) rent_cap: u64,
    /// The accounts that sign in the span.
    pub(crate) signers: &'g [Address],
    /// The signer inputs that the interface declares new accounts.
    pub(crate) created: Vec<Address>,
    pub(crate) kinds: Vec<DeclaredKind<'g>>,
}

/// A guarded account with what the guards read of it before the span.
pub(crate) struct Classified<'g> {
    /// The position of the account before the span.
    pub(crate) at: usize,
    pub(crate) account: &'g GuardedAccount<'g>,
    pub(crate) state: AccountState,
    pub(crate) token: Option<TokenAccount<'g>>,
    pub(crate) holding: Option<HeldIdentity<'g>>,
    pub(crate) closed_by_condition: bool,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Classified<'static>>() == 72);

/// The identity of a token account, borrowed from its data so that each classified account stays
/// small.
#[derive(Clone, Copy)]
pub(crate) struct HeldIdentity<'g> {
    pub(crate) program: TokenProgram,
    pub(crate) mint: &'g Address,
    pub(crate) authority: &'g Address,
}

impl<'g> HeldIdentity<'g> {
    /// The identity of `token`, which parses from `data`.
    fn of(token: TokenAccount<'_>, data: &'g [u8]) -> Option<Self> {
        let program = token.identity()?.program;
        let key = |range: Range<usize>| bytemuck::try_from_bytes::<Address>(data.get(range)?).ok();

        Some(Self { program, mint: key(MINT)?, authority: key(OWNER)? })
    }

    pub(crate) fn identity(self) -> TokenIdentity {
        TokenIdentity { program: self.program, mint: *self.mint, authority: *self.authority }
    }
}

impl<'g> GuardInputs<'g> {
    /// Gives each payer that is no signer input the guards of a signer input under `noOtherOutflows`
    /// (rule 5). Its lamport bound stays the payer's own.
    pub(crate) fn measure_payers(mut self) -> Self {
        let measured: Vec<&'g Address> = self.payers.measured(&self.owners).collect();

        self.owners.extend(measured.iter().copied());
        self.conditions.extend(measured.into_iter().map(|from| Condition::NoOtherOutflows { from }));
        self
    }

    /// The snapshot of the guards in `scope`, with the values of the accounts before the span.
    pub(crate) fn snapshot(&self, scope: Scope) -> Result<Snapshot, GuardError> {
        let classified: Vec<Classified<'g>> =
            self.accounts.iter().enumerate().map(|(at, account)| self.classify(at, account)).collect();
        let new_accounts = match scope {
            Scope::Every => {
                self.refuse_unguardable(&classified)?;
                self.new_account_guards(&classified)?
            }
            // An inflow that no account can receive leaves its new account to the fresh account guard.
            #[cfg(not(target_os = "solana"))]
            Scope::Authorities => self.new_account_guards(&classified).unwrap_or_default(),
        };

        let delegations = delegation_rules(&self.conditions)?;
        let mut snapshot = Snapshot::new(self.owners.clone(), delegations.clone(), self.accounts);

        if scope == Scope::Every {
            self.write_lamport_guards(&mut snapshot, &classified)?;
        }

        for account in &classified {
            self.write_checks_of(&mut snapshot, account, &new_accounts, &delegations, scope)?;
        }

        Ok(snapshot)
    }

    fn classify(&self, at: usize, account: &'g GuardedAccount<'g>) -> Classified<'g> {
        let declared = self.kinds.iter().any(|kind| kind.matches(account.owner, account.data));
        let token = account.token();
        let state = AccountState::of(account, token, declared);
        let holding = token
            .filter(|_| state == AccountState::Token { blank: false })
            .and_then(|token| HeldIdentity::of(token, account.data));

        Classified {
            at,
            account,
            state,
            token,
            holding,
            closed_by_condition: holding.is_some_and(|held| self.closes(held.authority, held.mint)),
        }
    }

    /// Fails for a plan that no guard can bound. A guard holds one account's change, so a token
    /// outflow or inflow needs one account of its owner. A closed account holds nothing, so no inflow
    /// to its owner and mint can hold. Its lamports must return to its owner, which only a lamport
    /// guard on the owner checks.
    fn refuse_unguardable(&self, classified: &[Classified<'_>]) -> Result<(), GuardError> {
        let several = movements(&self.conditions)
            .any(|movement| *movement.mint != SOL && holdings(classified, movement.owner, movement.mint) > 1);
        if several {
            return Err(GuardError::SeveralAccounts);
        }

        let inflow_to =
            |closed| inflows(&self.conditions).any(|inflow| inflow.amount > 0 && inflow.holding() == closed);
        if closes(&self.conditions).any(inflow_to) {
            return Err(GuardError::InflowToClosed);
        }

        let mut closed_owners = classified
            .iter()
            .filter(|account| account.closed_by_condition)
            .filter_map(|account| account.holding.map(|held| held.authority));

        match closed_owners.any(|owner| !self.guarded(owner)) {
            true => Err(GuardError::NoInflowAccount),
            false => Ok(()),
        }
    }

    /// A token inflow to an owner with no token account of the mint before the span must reach the
    /// owner's associated token account, which the span creates.
    fn new_account_guards(&self, classified: &[Classified<'_>]) -> Result<Vec<NewAccountGuard>, GuardError> {
        inflows(&self.conditions)
            .filter(|inflow| inflow.amount > 0)
            .filter_map(|Movement { owner, mint, amount }| match *mint == SOL {
                false if holdings(classified, owner, mint) == 0 => Some(self.new_account(owner, mint, amount)),
                true if !self.guarded(owner) => Some(Err(GuardError::NoInflowAccount)),
                false | true => None,
            })
            .collect()
    }

    /// Every check of one account other than its lamport floors.
    fn write_checks_of(
        &self,
        snapshot: &mut Snapshot,
        classified: &Classified<'_>,
        new_accounts: &[NewAccountGuard],
        delegations: &[DelegationRule],
        scope: Scope,
    ) -> Result<(), GuardError> {
        let (at, account) = (classified.at, classified.account);
        let address = account.address;
        let mut inflow_targets = new_accounts.iter().filter(|guard| guard.address == *address).peekable();
        let inflow_target = inflow_targets.peek().is_some();

        if scope == Scope::Every {
            if classified.closed_by_condition {
                snapshot.push(at, Check::NoLamports);
            }

            for guard in inflow_targets {
                snapshot.push(at, Check::NewTokenAccount { min: guard.min, identity: Box::new(guard.identity) });
            }

            let framed = self.signers.contains(address) && !self.created.contains(address);
            if *account.owner == SYSTEM_PROGRAM && framed {
                let data_len = u64::try_from(account.data.len()).map_err(|_| GuardError::Overflow)?;
                snapshot.push(at, Check::SystemFrame { data_len });
            }

            for range in declared_ranges(account, &self.kinds, &self.owners)? {
                snapshot.push(at, Check::Bytes { offset: range.start, bytes: kept(account, &range)? });
            }
        }

        if let Some(identity) =
            classified.holding.filter(|_| !classified.closed_by_condition).map(HeldIdentity::identity)
        {
            self.write_token_guard(snapshot, classified, identity, delegations, scope)?;
        }

        for range in kept_ranges(classified.state, account, &self.owners)? {
            snapshot.push(at, Check::TokenBytes { offset: range.start, bytes: kept(account, &range)? });
        }

        self.write_supply_guard(snapshot, classified)?;
        self.write_fresh_guard(snapshot, classified, inflow_target)?;

        if let Some(build) = self.remote {
            if let CoverageGuard::Covered(check) = CoverageGuard::for_remote(account, &self.kinds, build)? {
                snapshot.push(at, check);
            }
        }

        Ok(())
    }

    /// The identity and the amount of a token account, and the authorities of a kept owner. A
    /// delegation rule replaces the kept delegate with the rule.
    fn write_token_guard(
        &self,
        snapshot: &mut Snapshot,
        classified: &Classified<'_>,
        identity: TokenIdentity,
        delegations: &[DelegationRule],
        scope: Scope,
    ) -> Result<(), GuardError> {
        let min_change = self.token_bound(&identity)?;
        let delegation = delegations.iter().any(|rule| rule.matches(identity));
        let kept_owner = self.owners.contains(&identity.authority);

        if min_change.is_none() && !kept_owner && !delegation {
            return Ok(());
        }

        let (at, account) = (classified.at, classified.account);
        let token = classified.token.ok_or(GuardError::Violated)?;
        let floor = match (scope, min_change) {
            (Scope::Every, Some(change)) => {
                let amount = token.balance().ok_or(GuardError::Violated)?;

                i128::from(amount).checked_add(change).ok_or(GuardError::Overflow)?
            }
            (Scope::Every, None) => 0,
            #[cfg(not(target_os = "solana"))]
            (Scope::Authorities, _) => 0,
        };
        snapshot.push(at, Check::TokenHolding { identity: Box::new(identity), floor });

        match (kept_owner, delegation) {
            (false, _) => return Ok(()),
            (true, false) => {
                let before = token.delegation().ok_or(GuardError::Violated)?;
                snapshot.push(at, Check::DelegateWithin { before: Box::new(before) });
            }
            (true, true) => {}
        }

        let close = field(CLOSE_AUTHORITY)?;

        snapshot.push(at, Check::TokenBytes { offset: close.start, bytes: kept(account, &close)? });

        Ok(())
    }

    /// The least change of the amount of a token account with `identity`, from the token
    /// postconditions on its owner and mint, in one scan.
    fn token_bound(&self, identity: &TokenIdentity) -> Result<Option<i128>, GuardError> {
        let (owner, of) = (&identity.authority, &identity.mint);
        let mut bound = None;
        let mut sent = false;
        let mut kept = false;

        for condition in &self.conditions {
            match *condition {
                Condition::Outflow { from, mint, max } if from == owner && mint == of => {
                    sent = true;
                    bound = stricter(bound, Some(negate(max)?));
                }
                Condition::Inflow { to, mint, min } if to == owner && mint == of => {
                    bound = stricter(bound, Some(signed(min)?));
                }
                Condition::NoOtherOutflows { from } if from == owner => kept = true,
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::InvokesOnly { .. }
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. }
                | Condition::Closes { .. } => {}
            }
        }

        Ok(stricter(bound, (kept && !sent).then_some(0)))
    }

    /// The implementation's own ATA of `owner` for `mint` when it names one. Otherwise the ATA of each token
    /// program, which costs two derivations in a program.
    fn new_account(&self, owner: &Address, mint: &Address, min: u128) -> Result<NewAccountGuard, GuardError> {
        let min = u64::try_from(min).map_err(|_| GuardError::Overflow)?;
        let created = |address: Option<Address>| {
            self.accounts.iter().find(|account| {
                Some(*account.address) == address
                    && (account.data.is_empty() || is_blank_token_account(account.owner, account.data))
            })
        };
        let named = self.recipe.and_then(|recipe| recipe.associated_token_account(owner, mint));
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

            Some(guard(*account.address, program))
        };
        let mut candidates = [TokenProgram::Spl, TokenProgram::Token2022].into_iter().filter_map(derived);

        match (candidates.next(), candidates.next()) {
            (Some(account), None) => Ok(account),
            _ => Err(GuardError::NoInflowAccount),
        }
    }

    /// Whether a `closes` postcondition closes the token accounts of `owner` of `mint`.
    pub(crate) fn closes(&self, owner: &Address, mint: &Address) -> bool {
        closes(&self.conditions).any(|closed| closed.owner == owner && closed.mint == mint)
    }

    pub(crate) fn guarded(&self, address: &Address) -> bool {
        self.accounts.iter().any(|account| account.address == address)
    }
}

fn holdings(classified: &[Classified<'_>], owner: &Address, mint: &Address) -> usize {
    let of_holding = |held: HeldIdentity<'_>| held.authority == owner && held.mint == mint;

    classified.iter().filter(|account| account.holding.is_some_and(of_holding)).count()
}

pub(crate) fn inflows<'c>(conditions: &'c [Condition<'c>]) -> impl Iterator<Item = Movement<&'c Address, u128>> + 'c {
    conditions.iter().filter_map(|condition| match *condition {
        Condition::Inflow { to, mint, min } => Some(Movement { owner: to, mint, amount: min }),
        Condition::Outflow { .. }
        | Condition::NoOtherOutflows { .. }
        | Condition::InvokesOnly { .. }
        | Condition::Delegates { .. }
        | Condition::NoDelegate { .. }
        | Condition::Closes { .. } => None,
    })
}

/// Each outflow and each inflow, in the order of the conditions.
fn movements<'c>(conditions: &'c [Condition<'c>]) -> impl Iterator<Item = Movement<&'c Address, u128>> + 'c {
    conditions.iter().filter_map(|condition| match *condition {
        Condition::Outflow { from: owner, mint, max: amount } | Condition::Inflow { to: owner, mint, min: amount } => {
            Some(Movement { owner, mint, amount })
        }
        Condition::NoOtherOutflows { .. }
        | Condition::InvokesOnly { .. }
        | Condition::Delegates { .. }
        | Condition::NoDelegate { .. }
        | Condition::Closes { .. } => None,
    })
}

fn closes<'c>(conditions: &'c [Condition<'c>]) -> impl Iterator<Item = Holding<&'c Address>> + 'c {
    conditions.iter().filter_map(|condition| match *condition {
        Condition::Closes { from, mint } => Some(Holding { owner: from, mint }),
        Condition::Outflow { .. }
        | Condition::Inflow { .. }
        | Condition::NoOtherOutflows { .. }
        | Condition::InvokesOnly { .. }
        | Condition::Delegates { .. }
        | Condition::NoDelegate { .. } => None,
    })
}

/// The mint and the owner of a token account. A blank account holds nothing, so it gets the
/// guards of an account that does not exist, which keeps a plan's guards when someone creates the
/// account after planning.
pub(crate) fn holding(account: &GuardedAccount<'_>) -> Option<TokenIdentity> {
    account.token().filter(|token| !token.is_blank())?.identity()
}

impl<'a> GuardedAccount<'a> {
    pub(crate) fn closed(self) -> bool {
        self.lamports == 0 || (*self.owner == SYSTEM_PROGRAM && self.data.is_empty())
    }

    pub(crate) fn token(self) -> Option<TokenAccount<'a>> {
        if self.closed() {
            return None;
        }

        TokenAccount::parse(self.owner, self.data)
    }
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

/// An address that lives as long as a test needs it.
#[cfg(test)]
pub(crate) fn leaked(address: Address) -> &'static Address {
    alloc::boxed::Box::leak(alloc::boxed::Box::new(address))
}
