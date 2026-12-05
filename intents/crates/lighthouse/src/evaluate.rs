//! The guards evaluated in a program, for a span that a program runs by CPI. Lighthouse refuses to
//! run under CPI, so the registry's `check_intent_after` evaluates the same guards against the
//! guarded accounts before and after the span, with the bounds that the assertions encode.

use sdp_intents_engine::token::{
    is_token_account, AMOUNT, CLOSE_AUTHORITY, CLOSE_AUTHORITY_TAG, DELEGATE, DELEGATED_AMOUNT, DELEGATE_TAG, OWNER,
};
use sdp_intents_spec::Address;

use crate::assertions::Guard;
use crate::guards::{GuardedAccount, TokenGuard};
use crate::GuardError;

const SOME: [u8; 4] = [1, 0, 0, 0];
const SYSTEM_PROGRAM: Address = Address([0; 32]);

impl Guard<'_, '_> {
    /// Fails unless every guard holds from `self.accounts`, the state before the span, to `after`,
    /// the same accounts in the same order after it.
    pub fn holds(&self, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let guards = self.inputs()?.guards()?;
        let find = |address: &Address| after.iter().find(|account| account.address == *address);
        let before = |address: &Address| self.accounts.iter().find(|account| account.address == *address);

        for guard in &guards.lamports {
            let (before, after) = before(&guard.address).zip(find(&guard.address)).ok_or(GuardError::Violated)?;
            let change = i128::from(after.lamports).checked_sub(i128::from(before.lamports));
            check(change.is_some_and(|change| change >= guard.min_change))?;
        }

        for guard in &guards.tokens {
            let (before, after) = before(&guard.address).zip(find(&guard.address)).ok_or(GuardError::Violated)?;
            check(is_token(before))?;

            match is_closed(after) {
                true => closed_holds(guard, before.data)?,
                false => {
                    check(is_token(after))?;
                    token_holds(guard, before.data, after.data)?;
                }
            }
        }

        for guard in &guards.closed {
            check(find(&guard.address).is_some_and(|account| account.lamports == 0))?;
        }

        for guard in &guards.new_accounts {
            let account = find(&guard.address).ok_or(GuardError::Violated)?;
            let none = |tag: core::ops::Range<usize>| account.data.get(tag) == Some(&[0; 4][..]);
            let owned = account.data.get(OWNER) == Some(&guard.owner.0[..]);
            check(is_token(account) && amount(account.data)? >= guard.min)?;
            check(owned && none(DELEGATE_TAG) && none(CLOSE_AUTHORITY_TAG))?;
        }

        for guard in &guards.authorities {
            let (before, after) = before(&guard.address).zip(find(&guard.address)).ok_or(GuardError::Violated)?;
            let unchanged = guard.fields.iter().all(|field| {
                let range = usize::from(field.bytes.start)..usize::from(field.bytes.end);
                before.data.get(range.clone()).is_some() && before.data.get(range.clone()) == after.data.get(range)
            });
            check(unchanged)?;
        }

        for guard in &guards.declared {
            let (before, after) = before(&guard.address).zip(find(&guard.address)).ok_or(GuardError::Violated)?;
            check(guard.holds(before.data, after.data))?;
        }

        for guard in &guards.frames {
            let account = find(&guard.address).ok_or(GuardError::Violated)?;
            let data_len = u64::try_from(account.data.len()).map_err(|_| GuardError::Overflow)?;
            check(account.owner == SYSTEM_PROGRAM && data_len == guard.data_len)?;
        }

        Ok(())
    }
}

fn token_holds(guard: &TokenGuard, before: &[u8], after: &[u8]) -> Result<(), GuardError> {
    if let Some(min_change) = guard.min_change {
        let change = i128::from(amount(after)?).checked_sub(i128::from(amount(before)?));
        check(change.is_some_and(|change| change >= min_change))?;
    }

    // The assertions check a delegation whether or not the authorities are fixed, so this does too.
    if let Some(delegation) = guard.delegation {
        let delegate = after.get(DELEGATE).ok_or(GuardError::Violated)?;
        let named = match delegation.to {
            Some(to) => delegate.get(..4) == Some(&SOME[..]) && delegate.get(4..) == Some(&to.0[..]),
            None => delegate.get(..4) == Some(&[0; 4][..]),
        };
        let delegated = after.get(DELEGATED_AMOUNT).and_then(|bytes| bytes.try_into().ok()).map(u64::from_le_bytes);

        check(named && delegated.is_some_and(|delegated| delegated <= delegation.max))?;
    }

    if !guard.authorities_fixed {
        return Ok(());
    }

    let unchanged = |range: core::ops::Range<usize>| {
        before.get(range.clone()).is_some() && before.get(range.clone()) == after.get(range)
    };

    check(unchanged(OWNER) && unchanged(CLOSE_AUTHORITY) && (guard.delegation.is_some() || unchanged(DELEGATE)))
}

/// A token account that the span closed holds no lamports, or no data once the runtime cleans it.
fn is_closed(account: &GuardedAccount<'_>) -> bool {
    account.lamports == 0 || account.data.is_empty()
}

/// A closed account holds a zero balance, so it meets an amount bound only when ending at zero
/// does, and an inflow above zero fails. It has no authorities left to change.
fn closed_holds(guard: &TokenGuard, before: &[u8]) -> Result<(), GuardError> {
    match guard.min_change {
        Some(min_change) => check(i128::from(amount(before)?).checked_neg().is_some_and(|change| change >= min_change)),
        None => Ok(()),
    }
}

fn is_token(account: &GuardedAccount<'_>) -> bool {
    is_token_account(&account.owner, account.data)
}

fn amount(data: &[u8]) -> Result<u64, GuardError> {
    data.get(AMOUNT).and_then(|bytes| bytes.try_into().ok()).map(u64::from_le_bytes).ok_or(GuardError::Violated)
}

fn check(holds: bool) -> Result<(), GuardError> {
    if holds {
        Ok(())
    } else {
        Err(GuardError::Violated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `delegates` on an owner whose authorities no rule fixes still names its delegate, as the
    /// Lighthouse assertion does.
    #[test]
    fn a_delegation_holds_without_fixed_authorities() {
        let delegate = Address([9; 32]);
        let unfixed = TokenGuard {
            address: Address([1; 32]),
            min_change: None,
            authorities_fixed: false,
            delegation: Some(crate::guards::Delegation { to: Some(delegate), max: 10 }),
        };
        let mut delegated = before();
        delegated[72..76].copy_from_slice(&SOME);
        delegated[76..108].copy_from_slice(&delegate.0);
        delegated[121..129].copy_from_slice(&10u64.to_le_bytes());

        assert_eq!(token_holds(&unfixed, &before(), &delegated), Ok(()));
        assert_eq!(token_holds(&unfixed, &before(), &before()), Err(GuardError::Violated));
    }

    fn guard(min_change: Option<i128>) -> TokenGuard {
        TokenGuard { address: Address([1; 32]), min_change, authorities_fixed: true, delegation: None }
    }

    /// A token account that held 500 before the span.
    fn before() -> [u8; 165] {
        let mut data = [0u8; 165];
        data[64..72].copy_from_slice(&500u64.to_le_bytes());

        data
    }

    #[test]
    fn a_closed_account_reads_as_a_zero_balance() {
        assert_eq!(closed_holds(&guard(Some(-500)), &before()), Ok(()));
        assert_eq!(closed_holds(&guard(None), &before()), Ok(()));
        assert_eq!(closed_holds(&guard(Some(-499)), &before()), Err(GuardError::Violated));
    }

    #[test]
    fn a_closed_account_never_meets_an_inflow() {
        assert_eq!(closed_holds(&guard(Some(1)), &before()), Err(GuardError::Violated));
        assert_eq!(closed_holds(&guard(Some(1)), &[0u8; 165]), Err(GuardError::Violated));
    }
}
