//! The lamport guards. A key's SOL is its own lamports and the lamports of each guarded account that
//! only it can move: a nonce or stake account, a token account, a program's data, a buffer, a lookup
//! table, a vote account, a mint, or an account of a kind that the implementation declares. An outflow bound, `noOtherOutflows` and a payer's bound limit
//! the change of that sum, so the span cannot move a key's SOL out through an account that the key
//! controls. An inflow bound limits the key's own lamports, because SOL that moves between the key's
//! own accounts arrives nowhere.
//!
//! A token account that a `closes` postcondition closes is in no sum: its guard requires no
//! lamports, and its owner's bound rises by them instead.

use alloc::boxed::Box;
use alloc::vec::Vec;

use intents_engine::token::{TokenAccount, AMOUNT};
use intents_engine::Condition;
use intents_spec::Address;

use crate::controlled::movers;
use crate::guards::{add, negate, signed, stricter, Classified, GuardInputs, GuardedAccount, SOL};
use crate::kinds::AccountState;
use crate::snapshot::{Check, LamportSum, Snapshot};
use crate::GuardError;

/// The two payers and the two parties of a transfer.
const USUAL_SOL_SUBJECTS: usize = 4;

/// Which SOL postconditions a bound reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// Outflows and inflows, for an account that controls no other.
    Both,
    /// Outflows, `noOtherOutflows` and the payer's bound, for the sum of a key's SOL.
    Spend,
    /// Inflows, for the key's own lamports.
    Receive,
}

/// The SOL that an account holds outside a token amount: its lamports, less the amount of a native
/// token account, whose wrapped SOL the token guards bound. An account with no lamports holds none.
pub fn sol_held(account: &GuardedAccount<'_>) -> u64 {
    sol_outside_token(account, account.token())
}

/// [`sol_held`] of `account`, which parses as `token`.
fn sol_outside_token(account: &GuardedAccount<'_>, token: Option<TokenAccount<'_>>) -> u64 {
    let native = token.is_some_and(TokenAccount::is_native);
    let amount = account.data.get(AMOUNT).and_then(|bytes| bytes.try_into().ok()).map(u64::from_le_bytes);

    match (native, amount) {
        (true, Some(amount)) => account.lamports.saturating_sub(amount),
        (true, None) | (false, _) => account.lamports,
    }
}

impl GuardInputs<'_> {
    /// The floors of each key's SOL. A key with no other account under its control has one floor on
    /// its own lamports when it is guarded. Otherwise the spend bound applies to the sum, and the
    /// receive bound to its own lamports.
    pub(crate) fn write_lamport_guards(
        &self,
        snapshot: &mut Snapshot,
        classified: &[Classified<'_>],
    ) -> Result<(), GuardError> {
        let subjects = self.sol_subjects();
        let mut controlled = Vec::new();

        for account in classified.iter().filter(|account| !account.closed_by_condition) {
            if let Some(controller) = self.sole_mover(account)?.filter(|key| subjects.contains(key)) {
                controlled.push(Controlled { controller, at: account.at });
            }
        }

        for subject in &subjects {
            let own = self.accounts.iter().position(|account| account.address == subject);
            let controls = |pair: &&Controlled| pair.controller == *subject && Some(pair.at) != own;

            if !controlled.iter().any(|pair| controls(&pair)) {
                if let Some(own) = own {
                    self.write_bound(snapshot, classified, subject, Side::Both, &[own])?;
                }

                continue;
            }

            let mut members = Vec::with_capacity(controlled.len().saturating_add(1));
            members.extend(own);

            for pair in controlled.iter().filter(controls) {
                if !members.contains(&pair.at) {
                    members.push(pair.at);
                }
            }

            self.write_bound(snapshot, classified, subject, Side::Spend, &members)?;

            if let Some(own) = own {
                self.write_bound(snapshot, classified, subject, Side::Receive, &[own])?;
            }
        }

        Ok(())
    }

    /// The addresses that a lamport bound can name, each once: the payers, and the subject of each
    /// SOL outflow, SOL inflow, `noOtherOutflows`, and `closes`. Any other address has no bound.
    fn sol_subjects(&self) -> Vec<Address> {
        let named = self.conditions.iter().filter_map(|condition| match *condition {
            Condition::Outflow { from: owner, mint, .. } | Condition::Inflow { to: owner, mint, .. } => {
                (*mint == SOL).then_some(owner)
            }
            Condition::NoOtherOutflows { from } | Condition::Closes { from, .. } => Some(from),
            Condition::InvokesOnly { .. } | Condition::Delegates { .. } | Condition::NoDelegate { .. } => None,
        });
        let mut subjects = Vec::with_capacity(USUAL_SOL_SUBJECTS);

        for address in [self.payers.fee, self.payers.rent].into_iter().chain(named) {
            if !subjects.contains(address) {
                subjects.push(*address);
            }
        }

        subjects
    }

    /// The floor of the accounts at the positions `members` from the bound on `side` of `address`,
    /// when one exists.
    fn write_bound(
        &self,
        snapshot: &mut Snapshot,
        classified: &[Classified<'_>],
        address: &Address,
        side: Side,
        members: &[usize],
    ) -> Result<(), GuardError> {
        match self.lamport_bound(address, side, classified)? {
            Some(min_change) => self.write_floor(snapshot, classified, members, min_change),
            None => Ok(()),
        }
    }

    /// A floor on the raw lamports of one member, or on the SOL that several hold together. The two
    /// read a wrapped SOL account differently, so one member never becomes a sum of one.
    fn write_floor(
        &self,
        snapshot: &mut Snapshot,
        classified: &[Classified<'_>],
        members: &[usize],
        min_change: i128,
    ) -> Result<(), GuardError> {
        let before = |at: &usize| classified.get(*at).ok_or(GuardError::Violated);
        let (first, others) = members.split_first().ok_or(GuardError::Violated)?;

        if others.is_empty() {
            let floor =
                i128::from(before(first)?.account.lamports).checked_add(min_change).ok_or(GuardError::Overflow)?;
            snapshot.push(*first, Check::LamportsAtLeast { floor });

            return Ok(());
        }

        let held = members.iter().try_fold(0i128, |sum, at| {
            let member = before(at)?;

            sum.checked_add(i128::from(sol_outside_token(member.account, member.token))).ok_or(GuardError::Overflow)
        })?;
        let floor = held.checked_add(min_change).ok_or(GuardError::Overflow)?;
        snapshot.push(*first, Check::LamportSumAtLeast(Box::new(LamportSum { floor, others: others.to_vec() })));

        Ok(())
    }

    /// The key that alone can move the lamports of `account`, as `movers(..).sole()` reads it. A token
    /// account's owner, its close authority and the delegate of wrapped SOL need no list.
    fn sole_mover(&self, account: &Classified<'_>) -> Result<Option<Address>, GuardError> {
        let AccountState::Token { .. } = account.state else {
            return Ok(movers(account.state, account.account, &self.kinds)?.sole());
        };

        let token = account.token.ok_or(GuardError::Violated)?;
        let owner = token.identity().ok_or(GuardError::Violated)?.authority;
        let delegate = token.delegate().ok_or(GuardError::Violated)?.filter(|_| token.is_native());
        let close = token.close_authority().ok_or(GuardError::Violated)?;

        Ok([delegate, close].into_iter().flatten().all(|key| key == owner).then_some(owner))
    }

    /// The least lamport change on `side` of `address`: the strictest bound of the SOL
    /// postconditions on it, raised by what a `closes` returns to it, or the payer's own bound when
    /// no postcondition bounds a payer.
    fn lamport_bound(
        &self,
        address: &Address,
        side: Side,
        classified: &[Classified<'_>],
    ) -> Result<Option<i128>, GuardError> {
        let allowance = self.rent_allowance(address);
        let reclaimed = classified
            .iter()
            .filter(|account| account.closed_by_condition)
            .filter(|account| account.holding.is_some_and(|held| held.authority == address))
            .try_fold(0u64, |sum, account| sum.checked_add(account.account.lamports).ok_or(GuardError::Overflow))?;
        let raised = match (self.postcondition_lamport_bound(address, side)?, reclaimed, side) {
            (stated, 0, _) | (stated @ None, _, Side::Receive) => stated,
            (stated, reclaimed, Side::Both | Side::Spend | Side::Receive) => {
                let base = stated.unwrap_or(negate(u128::from(allowance))?);

                Some(base.checked_add(i128::from(reclaimed)).ok_or(GuardError::Overflow)?)
            }
        };
        let payer = (address == self.payers.rent || address == self.payers.fee) && side != Side::Receive;

        match (raised, payer) {
            (None, true) => Ok(Some(negate(u128::from(allowance))?)),
            (raised, _) => Ok(raised),
        }
    }

    /// The strictest bound of the SOL postconditions on `side` of `address`, in one scan.
    fn postcondition_lamport_bound(&self, address: &Address, side: Side) -> Result<Option<i128>, GuardError> {
        let allowance = self.rent_allowance(address);
        let (spends, receives) = (side != Side::Receive, side != Side::Spend);
        let mut bound = None;
        let mut sent = false;
        let mut kept = false;

        for condition in &self.conditions {
            match *condition {
                Condition::Outflow { from, mint, max } if from == address && *mint == SOL => {
                    sent = true;

                    if spends {
                        bound = stricter(bound, Some(negate(add(max, allowance)?)?));
                    }
                }
                Condition::Inflow { to, mint, min } if receives && to == address && *mint == SOL => {
                    let floor = signed(min)?.checked_sub(i128::from(allowance)).ok_or(GuardError::Overflow)?;
                    bound = stricter(bound, Some(floor));
                }
                Condition::NoOtherOutflows { from } if spends && from == address => kept = true,
                Condition::Outflow { .. }
                | Condition::Inflow { .. }
                | Condition::NoOtherOutflows { .. }
                | Condition::InvokesOnly { .. }
                | Condition::Delegates { .. }
                | Condition::NoDelegate { .. }
                | Condition::Closes { .. } => {}
            }
        }

        match kept && !sent {
            true => Ok(stricter(bound, Some(negate(u128::from(allowance))?))),
            false => Ok(bound),
        }
    }

    pub(crate) fn rent_allowance(&self, address: &Address) -> u64 {
        if address == self.payers.rent {
            self.rent_cap
        } else {
            0
        }
    }
}

/// The guarded account at position `at`, whose lamports `controller` can take.
struct Controlled {
    controller: Address,
    at: usize,
}
