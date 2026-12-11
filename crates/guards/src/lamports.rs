//! The lamport guards. A key's SOL is its own lamports and the lamports of each guarded account that
//! it can withdraw or close: a nonce or stake account, a token account, a program's data, a buffer,
//! a lookup table, a vote account, a Token-2022 mint with a close authority, or an account of a kind
//! that the implementation declares. An outflow bound, `noOtherOutflows` and a payer's bound limit
//! the change of that sum, so the span cannot move a key's SOL out through an account that the key
//! controls. An inflow bound limits the key's own lamports, because SOL that moves between the key's
//! own accounts arrives nowhere.
//!
//! A token account that a `closes` postcondition closes is in no sum: its guard requires no
//! lamports, and its owner's bound rises by them instead.

use alloc::vec::Vec;

use sdp_intents_engine::token::{is_token_account, AMOUNT};
use sdp_intents_spec::{Address, Movement};

use crate::controlled::withdrawers;
use crate::guards::{add, holding, is_outflow, negate, signed, stricter, GuardInputs, GuardedAccount, SOL};
use crate::kinds::AccountState;
use crate::snapshot::{Check, SnapshotWriter};
use crate::GuardError;

/// The `COption` tag of a native token account's reserve, and the reserve.
const IS_NATIVE_TAG: core::ops::Range<usize> = 109..113;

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
    let native = is_token_account(&account.owner, account.data)
        && account.data.get(IS_NATIVE_TAG).is_some_and(|tag| tag != [0; 4]);
    let amount = account.data.get(AMOUNT).and_then(|bytes| bytes.try_into().ok()).map(u64::from_le_bytes);

    match (native, amount) {
        (true, Some(amount)) => account.lamports.saturating_sub(amount),
        (true, None) | (false, _) => account.lamports,
    }
}

impl GuardInputs<'_> {
    pub(crate) fn write_lamport_guards(
        &self,
        writer: &mut SnapshotWriter<'_>,
        states: &[AccountState],
    ) -> Result<(), GuardError> {
        let subjects = self.sol_subjects();
        let controlled = self.controlled(states, &subjects)?;

        subjects.iter().try_for_each(|subject| self.write_guards_of(writer, subject, &controlled))
    }

    /// The addresses that a lamport bound can name, each once: the payers, and the subject of each
    /// SOL outflow, SOL inflow, `noOtherOutflows`, and `closes`. Any other address has no bound.
    fn sol_subjects(&self) -> Vec<Address> {
        let named = self.conditions.iter().filter_map(|condition| {
            let sol = condition.outflow().or(condition.inflow()).filter(|movement| movement.mint == SOL);

            sol.map(|movement| movement.owner)
                .or(condition.no_other_outflows())
                .or(condition.closes().map(|closed| closed.owner))
        });

        [*self.payers.fee, *self.payers.rent].into_iter().chain(named).fold(Vec::new(), |mut subjects, address| {
            if !subjects.contains(&address) {
                subjects.push(address);
            }

            subjects
        })
    }

    /// The guards of `address`'s SOL. With no other account under its control, one floor bounds its
    /// own lamports when it is guarded. Otherwise the spend bound applies to the sum, and the receive
    /// bound to its own lamports.
    fn write_guards_of(
        &self,
        writer: &mut SnapshotWriter<'_>,
        address: &Address,
        controlled: &[Controlled],
    ) -> Result<(), GuardError> {
        let own = self.guarded(address);
        let others = controlled
            .iter()
            .filter(|pair| pair.controller == *address && pair.account != *address)
            .map(|pair| pair.account)
            .fold(Vec::new(), |mut others: Vec<Address>, account| {
                if !others.contains(&account) {
                    others.push(account);
                }

                others
            });

        if others.is_empty() {
            return match own {
                true => self.write_bound(writer, address, Side::Both, &[*address]),
                false => Ok(()),
            };
        }

        let members: Vec<Address> = own.then_some(*address).into_iter().chain(others).collect();
        self.write_bound(writer, address, Side::Spend, &members)?;

        match own {
            true => self.write_bound(writer, address, Side::Receive, &[*address]),
            false => Ok(()),
        }
    }

    /// The floor of `members` from the bound on `side` of `address`, when one exists.
    fn write_bound(
        &self,
        writer: &mut SnapshotWriter<'_>,
        address: &Address,
        side: Side,
        members: &[Address],
    ) -> Result<(), GuardError> {
        match self.lamport_bound(address, side)? {
            Some(min_change) => self.write_floor(writer, members, min_change),
            None => Ok(()),
        }
    }

    /// A floor on the raw lamports of one member, or on the SOL that several hold together. The two
    /// read a wrapped SOL account differently, so one member never becomes a sum of one.
    fn write_floor(
        &self,
        writer: &mut SnapshotWriter<'_>,
        members: &[Address],
        min_change: i128,
    ) -> Result<(), GuardError> {
        let before = |address: &Address| {
            self.accounts.iter().find(|account| account.address == *address).ok_or(GuardError::Violated)
        };
        let (first, others) = members.split_first().ok_or(GuardError::Violated)?;

        if others.is_empty() {
            let floor = i128::from(before(first)?.lamports).checked_add(min_change).ok_or(GuardError::Overflow)?;

            return writer.push(first, Check::LamportsAtLeast { floor });
        }

        let held = members.iter().try_fold(0i128, |sum, member| {
            sum.checked_add(i128::from(sol_held(before(member)?))).ok_or(GuardError::Overflow)
        })?;
        let floor = held.checked_add(min_change).ok_or(GuardError::Overflow)?;
        let others = others.iter().map(|other| writer.index(other)).collect::<Result<Vec<u8>, _>>()?;

        writer.push(first, Check::LamportSumAtLeast { floor, others: &others })
    }

    /// Each guarded account, other than one that a `closes` names, with each key of `subjects` that
    /// can take its lamports.
    fn controlled(&self, states: &[AccountState], subjects: &[Address]) -> Result<Vec<Controlled>, GuardError> {
        self.accounts.iter().zip(states).filter(|(account, _)| !self.closed_by_condition(account)).try_fold(
            Vec::new(),
            |mut pairs, (account, state)| {
                let keys = withdrawers(*state, account, &self.kinds)?;
                let bounded = keys.into_iter().filter(|key| subjects.contains(key));
                pairs.extend(bounded.map(|controller| Controlled { controller, account: account.address }));

                Ok(pairs)
            },
        )
    }

    /// The least lamport change on `side` of `address`: the strictest bound of the SOL
    /// postconditions on it, raised by what a `closes` returns to it, or the payer's own bound when
    /// no postcondition bounds a payer.
    fn lamport_bound(&self, address: &Address, side: Side) -> Result<Option<i128>, GuardError> {
        let reclaimed = self.reclaimed_lamports(address)?;
        let stated = self.postcondition_lamport_bound(address, side)?;
        let raised = match (stated, reclaimed, side) {
            (stated, 0, _) | (stated @ None, _, Side::Receive) => stated,
            (stated, reclaimed, Side::Both | Side::Spend | Side::Receive) => {
                let base = stated.unwrap_or(negate(u128::from(self.rent_allowance(address)))?);

                Some(base.checked_add(i128::from(reclaimed)).ok_or(GuardError::Overflow)?)
            }
        };
        let payer = (address == self.payers.rent || address == self.payers.fee) && side != Side::Receive;

        match (raised, payer) {
            (None, true) => Ok(Some(negate(u128::from(self.rent_allowance(address)))?)),
            (raised, _) => Ok(raised),
        }
    }

    pub(crate) fn rent_allowance(&self, address: &Address) -> u64 {
        if address == self.payers.rent {
            self.rent_cap
        } else {
            0
        }
    }

    /// The lamports before the span of the token accounts of `owner` that a `closes` postcondition
    /// closes.
    fn reclaimed_lamports(&self, owner: &Address) -> Result<u64, GuardError> {
        if !self.closes_any() {
            return Ok(0);
        }

        self.accounts
            .iter()
            .filter(|account| holding(account).is_some_and(|held| held.authority == *owner && self.closes(&held)))
            .try_fold(0u64, |sum, account| sum.checked_add(account.lamports).ok_or(GuardError::Overflow))
    }

    fn postcondition_lamport_bound(&self, address: &Address, side: Side) -> Result<Option<i128>, GuardError> {
        let allowance = self.rent_allowance(address);
        let sol_outflow = self.conditions.iter().any(|condition| is_outflow(condition, address, &SOL));
        let (spends, receives) = (side != Side::Receive, side != Side::Spend);

        let bounds = |movement: &Movement<Address, u128>| movement.owner == *address && movement.mint == SOL;

        self.conditions.iter().try_fold(None, |bound, condition| {
            let spend = condition.outflow().filter(|outflow| spends && bounds(outflow));
            let kept = condition.no_other_outflows().filter(|from| spends && !sol_outflow && from == address);
            let receive = condition.inflow().filter(|inflow| receives && bounds(inflow));

            let spend = spend.map(|outflow| negate(add(outflow.amount, allowance)?)).transpose()?;
            let kept = kept.map(|_| negate(u128::from(allowance))).transpose()?;
            let receive = receive
                .map(|inflow| signed(inflow.amount)?.checked_sub(i128::from(allowance)).ok_or(GuardError::Overflow))
                .transpose()?;

            Ok(stricter(bound, spend.or(kept).or(receive)))
        })
    }
}

/// A guarded account whose lamports `controller` can take.
struct Controlled {
    controller: Address,
    account: Address,
}
