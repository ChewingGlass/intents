use alloc::vec::Vec;

use sdp_intents_engine::token::{Delegation, DelegationState, TokenIdentity};
use sdp_intents_engine::Condition;
use sdp_intents_spec::Address;

use crate::GuardError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DelegationRule {
    pub(crate) owner: Address,
    pub(crate) mint: Address,
    pub(crate) requirement: DelegationState,
}

impl DelegationRule {
    pub(crate) fn matches(self, identity: TokenIdentity) -> bool {
        self.owner == identity.authority && self.mint == identity.mint
    }

    fn intersect(&mut self, rule: Self) -> Result<(), GuardError> {
        self.requirement = match (self.requirement, rule.requirement) {
            (DelegationState::None, DelegationState::None) => DelegationState::None,
            (DelegationState::Some(first), DelegationState::Some(second)) if first.delegate == second.delegate => {
                DelegationState::Some(Delegation {
                    delegate: first.delegate,
                    allowance: first.allowance.min(second.allowance),
                })
            }
            (DelegationState::Some(_), DelegationState::Some(_))
            | (DelegationState::None, DelegationState::Some(_))
            | (DelegationState::Some(_), DelegationState::None) => return Err(GuardError::ConflictingDelegation),
        };

        Ok(())
    }
}

pub(crate) fn delegation_rules(conditions: &[Condition]) -> Result<Vec<DelegationRule>, GuardError> {
    conditions
        .iter()
        .filter_map(Condition::delegate_rule)
        .map(|rule| DelegationRule {
            owner: rule.holding.owner,
            mint: rule.holding.mint,
            requirement: match rule.delegate {
                Some(allowance) => DelegationState::Some(Delegation {
                    delegate: allowance.to,
                    allowance: u64::try_from(allowance.max).unwrap_or(u64::MAX),
                }),
                None => DelegationState::None,
            },
        })
        .try_fold(Vec::<DelegationRule>::new(), |mut rules, rule| {
            if let Some(existing) =
                rules.iter_mut().find(|existing| existing.owner == rule.owner && existing.mint == rule.mint)
            {
                existing.intersect(rule)?;
            } else {
                rules.push(rule);
            }

            Ok(rules)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_engine::token::{DELEGATED_AMOUNT, DELEGATE_TAG, MINT, OWNER, TOKEN_PROGRAM};
    use sdp_intents_engine::Payers;

    use crate::guards::{GuardInputs, GuardedAccount, Scope};
    use crate::SnapshotView;

    const OWNER_KEY: Address = Address([1; 32]);
    const MINT_KEY: Address = Address([2; 32]);
    const DELEGATE_KEY: Address = Address([3; 32]);
    const PAYER: Address = Address([4; 32]);
    const TOKEN: Address = Address([5; 32]);

    fn delegates(to: Address, max: u128) -> Condition {
        Condition::Delegates { from: OWNER_KEY, mint: MINT_KEY, to, max }
    }

    fn token_data(max: u64) -> [u8; 165] {
        let mut data = [0; 165];
        data[MINT].copy_from_slice(&MINT_KEY.0);
        data[OWNER].copy_from_slice(&OWNER_KEY.0);
        data[DELEGATE_TAG].copy_from_slice(&1u32.to_le_bytes());
        data[DELEGATE_TAG.end..108].copy_from_slice(&DELEGATE_KEY.0);
        data[DELEGATED_AMOUNT].copy_from_slice(&max.to_le_bytes());

        data
    }

    fn token(data: &[u8]) -> GuardedAccount<'_> {
        GuardedAccount { address: TOKEN, owner: TOKEN_PROGRAM, lamports: 1, data }
    }

    fn holds(
        conditions: &[Condition],
        before: GuardedAccount<'_>,
        after: GuardedAccount<'_>,
    ) -> Result<(), GuardError> {
        holds_all(conditions, &[before], &[after])
    }

    fn holds_all(
        conditions: &[Condition],
        before: &[GuardedAccount<'_>],
        after: &[GuardedAccount<'_>],
    ) -> Result<(), GuardError> {
        let inputs = GuardInputs {
            conditions: conditions.to_vec(),
            owners: Vec::new(),
            remote: None,
            accounts: before,
            named_atas: Vec::new(),
            payers: Payers { fee: &PAYER, rent: &PAYER },
            rent_cap: 0,
            signers: &[],
            kinds: Vec::new(),
        };
        let bytes = inputs.snapshot(Scope::Every)?;

        SnapshotView::parse(&bytes)?.holds(after)
    }

    #[test]
    fn both_orders_enforce_the_lower_bound_on_existing_and_fresh_accounts() {
        let lower = delegates(DELEGATE_KEY, 40);
        let higher = delegates(DELEGATE_KEY, 80);
        let unallocated = GuardedAccount { address: TOKEN, owner: Address::default(), lamports: 0, data: &[] };
        let existing = token_data(20);

        for before in [unallocated, token(&existing)] {
            for conditions in [[lower, higher], [higher, lower]] {
                assert_eq!(holds(&conditions, before, token(&token_data(40))), Ok(()));
                assert_eq!(holds(&conditions, before, token(&token_data(41))), Err(GuardError::Violated));
            }
        }
    }

    /// An account that no check names, which ends as a delegated token account of the rule's owner
    /// and mint, still meets the rule, because the rule reads every account of the span.
    #[test]
    fn a_new_delegated_account_cannot_escape_a_delegation_rule() {
        let prohibition = Condition::NoDelegate { from: OWNER_KEY, mint: MINT_KEY };
        let mut plain = token_data(0);
        plain[DELEGATE_TAG.start..108].fill(0);
        let pool = GuardedAccount { address: Address([6; 32]), owner: Address([9; 32]), lamports: 1, data: &[5] };
        let delegated = token_data(40);
        let taken = GuardedAccount { owner: TOKEN_PROGRAM, data: &delegated, ..pool };

        assert_eq!(holds_all(&[prohibition], &[token(&plain), pool], &[token(&plain), pool]), Ok(()));
        assert_eq!(
            holds_all(&[prohibition], &[token(&plain), pool], &[token(&plain), taken]),
            Err(GuardError::Violated)
        );
    }

    #[test]
    fn different_delegates_and_a_prohibition_conflict_in_both_orders() {
        let grant = delegates(DELEGATE_KEY, u128::MAX);
        let prohibition = Condition::NoDelegate { from: OWNER_KEY, mint: MINT_KEY };

        for conflicting in [delegates(PAYER, 40), prohibition] {
            for conditions in [[grant, conflicting], [conflicting, grant]] {
                assert_eq!(delegation_rules(&conditions), Err(GuardError::ConflictingDelegation));
            }
        }
    }
}
