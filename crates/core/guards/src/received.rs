//! The amount of a mint that a span adds to what an owner holds. `execute` gives it to a later step
//! that spends the output of the span.
//!
//! The caller measures the holding before the span, keeps only this module's owned values, and
//! measures again after the span. A decrease is an amount of zero.

use alloc::vec::Vec;

use intents_engine::DeclaredKind;
use intents_spec::Address;

use crate::controlled::sol_controller;
use crate::guards::{holding, GuardedAccount, SOL};
use crate::lamports::sol_held;
use crate::GuardError;

/// What `owner` holds of `mint` in the accounts that a span can change, before the span.
pub struct HoldingBefore {
    owner: Address,
    mint: Address,
    /// The other accounts whose SOL `owner` can take. It is empty for a token.
    controlled: Vec<Address>,
    held: Held,
}

/// An amount in the smallest unit of the mint.
#[derive(Clone, Copy)]
struct Held {
    /// The owner's own lamports, or the balance of its token accounts.
    direct: u64,
    /// `direct`, and the SOL of each account that the owner controls.
    total: u64,
}

impl HoldingBefore {
    pub fn of(
        owner: Address,
        mint: Address,
        accounts: &[GuardedAccount<'_>],
        kinds: &[DeclaredKind<'_>],
    ) -> Result<Self, GuardError> {
        let controlled = match mint == SOL {
            true => controlled_by_owner(&owner, accounts, kinds)?,
            false => Vec::new(),
        };
        let held = held(&owner, &mint, &controlled, accounts)?;

        Ok(Self { owner, mint, controlled, held })
    }

    /// The amount that the span added. SOL counts only when it raises the owner's own lamports and
    /// the total. So SOL from an account that the owner already controls adds nothing.
    pub fn received(&self, after: &[GuardedAccount<'_>]) -> Result<u64, GuardError> {
        Ok(increase(self.held, held(&self.owner, &self.mint, &self.controlled, after)?))
    }
}

fn increase(before: Held, after: Held) -> u64 {
    after.direct.saturating_sub(before.direct).min(after.total.saturating_sub(before.total))
}

/// The accounts before the span. SOL that the owner puts in an account that the span creates is then
/// not in the total, so it lowers the amount.
fn controlled_by_owner(
    owner: &Address,
    accounts: &[GuardedAccount<'_>],
    kinds: &[DeclaredKind<'_>],
) -> Result<Vec<Address>, GuardError> {
    accounts.iter().filter(|account| account.address != owner).try_fold(Vec::new(), |mut controlled, account| {
        if sol_controller(account, kinds)? == Some(*owner) {
            controlled.push(*account.address);
        }

        Ok(controlled)
    })
}

fn held(
    owner: &Address,
    mint: &Address,
    controlled: &[Address],
    accounts: &[GuardedAccount<'_>],
) -> Result<Held, GuardError> {
    if *mint != SOL {
        let of_owner = |account: &&GuardedAccount<'_>| {
            holding(account).is_some_and(|token| token.authority == *owner && token.mint == *mint)
        };
        let balance = |account: &GuardedAccount<'_>| account.token().and_then(|token| token.balance());
        let direct = sum(accounts.iter().filter(of_owner).filter_map(balance))?;

        return Ok(Held { direct, total: direct });
    }

    let direct = sum(accounts.iter().filter(|account| account.address == owner).map(|account| account.lamports))?;
    let others = sum(accounts.iter().filter(|account| controlled.contains(&account.address)).map(sol_held))?;

    Ok(Held { direct, total: direct.checked_add(others).ok_or(GuardError::Overflow)? })
}

fn sum(mut amounts: impl Iterator<Item = u64>) -> Result<u64, GuardError> {
    amounts.try_fold(0u64, u64::checked_add).ok_or(GuardError::Overflow)
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// A step that spends the amount takes no SOL that the owner already controlled.
    #[kani::proof]
    fn the_amount_never_exceeds_the_increase_of_the_total() {
        let [before, after] = [(); 2].map(|()| Held { direct: kani::any(), total: kani::any() });
        let added = increase(before, after);

        assert!(added == 0 || added <= after.total - before.total);
        assert!(added == 0 || added <= after.direct - before.direct);
    }
}

#[cfg(test)]
mod tests {
    use intents_engine::token::{AMOUNT, MINT, OWNER, TOKEN_PROGRAM};

    use super::*;
    use crate::guards::leaked;
    use crate::kinds::{STAKE_PROGRAM, SYSTEM_PROGRAM};

    const OWNER_KEY: Address = Address([1; 32]);
    const OTHER: Address = Address([2; 32]);
    const BUY: Address = Address([3; 32]);

    fn token(mint: Address, owner: Address, amount: u64) -> Vec<u8> {
        let mut data = alloc::vec![0; 165];
        data[MINT].copy_from_slice(&mint.0);
        data[OWNER].copy_from_slice(&owner.0);
        data[AMOUNT].copy_from_slice(&amount.to_le_bytes());
        data[108] = 1;

        data
    }

    fn token_account(address: u8, data: &[u8]) -> GuardedAccount<'_> {
        GuardedAccount { address: leaked(Address([address; 32])), owner: &TOKEN_PROGRAM, lamports: 2_039_280, data }
    }

    fn wallet(lamports: u64) -> GuardedAccount<'static> {
        GuardedAccount { address: &OWNER_KEY, owner: &SYSTEM_PROGRAM, lamports, data: &[] }
    }

    fn received(mint: Address, before: &[GuardedAccount<'_>], after: &[GuardedAccount<'_>]) -> u64 {
        HoldingBefore::of(OWNER_KEY, mint, before, &[]).unwrap().received(after).unwrap()
    }

    #[test]
    fn a_token_counts_each_account_of_the_owner_and_no_other() {
        let [held, others, wrong_mint] = [token(BUY, OWNER_KEY, 40), token(BUY, OTHER, 7), token(OTHER, OWNER_KEY, 7)];
        let before = [token_account(10, &held), token_account(11, &others), token_account(12, &wrong_mint)];
        let [grown, others, wrong_mint] =
            [token(BUY, OWNER_KEY, 65), token(BUY, OTHER, 90), token(OTHER, OWNER_KEY, 9)];
        let created = token(BUY, OWNER_KEY, 5);
        let after = [
            token_account(10, &grown),
            token_account(11, &others),
            token_account(12, &wrong_mint),
            token_account(13, &created),
        ];

        assert_eq!(received(BUY, &before, &after), 30);
        assert_eq!(received(BUY, &after, &before), 0);
    }

    /// A move between two token accounts of the owner adds nothing.
    #[test]
    fn a_token_from_another_account_of_the_owner_adds_nothing() {
        let [first, second] = [token(BUY, OWNER_KEY, 40), token(BUY, OWNER_KEY, 0)];
        let [emptied, filled] = [token(BUY, OWNER_KEY, 0), token(BUY, OWNER_KEY, 40)];
        let before = [token_account(10, &first), token_account(11, &second)];
        let after = [token_account(10, &emptied), token_account(11, &filled)];

        assert_eq!(received(BUY, &before, &after), 0);
    }

    #[test]
    fn sol_counts_the_lamports_that_reach_the_owner() {
        assert_eq!(received(SOL, &[wallet(100)], &[wallet(175)]), 75);
        assert_eq!(received(SOL, &[wallet(100)], &[wallet(60)]), 0);
    }

    /// A stake account that the owner can withdraw holds the owner's SOL already.
    #[test]
    fn sol_from_an_account_that_the_owner_controls_adds_nothing() {
        let mut data = alloc::vec![0; 200];
        data[..4].copy_from_slice(&1u32.to_le_bytes());
        data[12..44].copy_from_slice(&OWNER_KEY.0);
        data[44..76].copy_from_slice(&OWNER_KEY.0);
        let stake =
            |lamports| GuardedAccount { address: &Address([20; 32]), owner: &STAKE_PROGRAM, lamports, data: &data };

        assert_eq!(received(SOL, &[wallet(10), stake(90)], &[wallet(100), stake(0)]), 0);
        assert_eq!(received(SOL, &[wallet(10), stake(90)], &[wallet(105), stake(0)]), 5);
        assert_eq!(received(SOL, &[wallet(10), stake(90)], &[wallet(100), stake(90)]), 90);
    }

    /// The rent of a token account that the owner opens in the span lowers the amount.
    #[test]
    fn rent_that_the_owner_pays_in_the_span_lowers_the_amount() {
        let opened = token(BUY, OWNER_KEY, 0);
        let after = [wallet(3_000_000), token_account(10, &opened)];

        assert_eq!(received(SOL, &[wallet(1_000_000)], &after), 2_000_000);
    }
}
