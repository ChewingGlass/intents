//! A step's guards with the state that they compare against. A snapshot owns the values from before
//! the span, because a program cannot hold a borrow of an account across a CPI.

use alloc::vec::Vec;
use core::ops::Range;

use intents_engine::token::{DelegationState, TokenIdentity};
use intents_spec::Address;

use crate::coverage::{declared_holds, labels_identity, native_supported};
use crate::delegation::DelegationRule;
use crate::fresh::{fresh_holds, u64_at};
use crate::guards::GuardedAccount;
use crate::kinds::SYSTEM_PROGRAM;
use crate::lamports::sol_held;
use crate::GuardError;

/// One check of one account.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Check {
    /// A floor of the raw lamports.
    LamportsAtLeast {
        floor: i128,
    },
    NoLamports,
    /// The System program as the owner, and the data length.
    SystemFrame {
        data_len: u64,
    },
    /// A closed account holds zero.
    TokenHolding {
        identity: TokenIdentity,
        floor: i128,
    },
    /// The bytes at `offset`. A closed account passes, because the lamport guards count where its
    /// lamports went.
    TokenBytes {
        offset: u16,
        bytes: Vec<u8>,
    },
    /// A ceiling of the integer at `offset`. A closed account passes.
    TokenAtMost {
        offset: u16,
        max: u64,
    },
    NewTokenAccount {
        min: u64,
        identity: TokenIdentity,
    },
    /// The bytes at `offset`. A closed account fails.
    Bytes {
        offset: u16,
        bytes: Vec<u8>,
    },
    /// A floor of the SOL that this account and `others` hold together. `others` holds an index
    /// into the snapshot's addresses for each other account.
    LamportSumAtLeast {
        floor: i128,
        others: Vec<u8>,
    },
    /// An account that held nothing. `kept_owner` is the key that keeps owning it, and `supply`
    /// is the most that it may mint if it ends a mint.
    FreshAccount {
        kept_owner: Option<Address>,
        supply: u64,
    },
    DelegateWithin {
        before: DelegationState,
    },
    CoveredNative,
    CoveredDeclared {
        owner: Address,
        data_len: u16,
        discriminator: Vec<u8>,
    },
    CoveredLabels {
        lamports: u64,
        identity: Vec<u8>,
    },
}

impl Check {
    /// Whether the check holds for `account` after the span. `snapshot` gives the
    /// addresses and kept keys, and `after` every account, for a check that reads several.
    fn holds(&self, account: &GuardedAccount<'_>, snapshot: &Snapshot, after: &[GuardedAccount<'_>]) -> bool {
        let data = account.data;
        let closed = account.closed();

        match self {
            Self::LamportsAtLeast { floor } => i128::from(account.lamports) >= *floor,
            Self::NoLamports => account.lamports == 0,
            Self::SystemFrame { data_len } => {
                account.owner == SYSTEM_PROGRAM && u64::try_from(data.len()).is_ok_and(|len| len == *data_len)
            }
            Self::TokenHolding { floor, .. } if closed => *floor <= 0,
            Self::TokenHolding { identity, floor } => account.token().is_some_and(|token| {
                token.identity() == Some(*identity)
                    && token.balance().is_some_and(|amount| i128::from(amount) >= *floor)
            }),
            Self::TokenBytes { .. } | Self::TokenAtMost { .. } if closed => true,
            Self::TokenBytes { offset, bytes } | Self::Bytes { offset, bytes } => {
                bytes_at(data, *offset, bytes.len()) == Some(bytes.as_slice())
            }
            Self::TokenAtMost { offset, max } => u64_at(data, usize::from(*offset)).is_some_and(|value| value <= *max),
            Self::NewTokenAccount { min, identity } => account.token().is_some_and(|token| {
                token.identity() == Some(*identity)
                    && token.balance().is_some_and(|amount| amount >= *min)
                    && token.close_authority() == Some(None)
                    && token.delegation().is_some_and(|state| state.meets(snapshot.delegation_for(*identity)))
            }),
            Self::LamportSumAtLeast { floor, others } => {
                let other = |index: &u8| snapshot.account(*index, after).map(|other| i128::from(sol_held(other)));
                let sum =
                    others.iter().try_fold(i128::from(sol_held(account)), |sum, index| sum.checked_add(other(index)?));

                sum.is_some_and(|sum| sum >= *floor)
            }
            Self::FreshAccount { kept_owner, supply } => fresh_holds(account, kept_owner.as_ref(), *supply, snapshot),
            Self::DelegateWithin { .. } if closed => true,
            Self::DelegateWithin { before } => account
                .token()
                .and_then(|token| token.delegation())
                .is_some_and(|after| before.permits_reduction_to(after)),
            Self::CoveredNative => native_supported(account),
            Self::CoveredDeclared { owner, data_len, discriminator } => {
                declared_holds(account, *owner, *data_len, discriminator)
            }
            Self::CoveredLabels { lamports, identity } => {
                account.lamports >= *lamports && labels_identity(account) == Some(identity.as_slice())
            }
        }
    }
}

fn bytes_at(data: &[u8], offset: u16, len: usize) -> Option<&[u8]> {
    data.get(usize::from(offset)..)?.get(..len)
}

/// The bytes of `range` in `before`, which a check keeps.
pub(crate) fn kept(before: &GuardedAccount<'_>, range: &Range<u16>) -> Result<Vec<u8>, GuardError> {
    let bytes = before.data.get(usize::from(range.start)..usize::from(range.end)).ok_or(GuardError::Violated)?;

    Ok(bytes.to_vec())
}

/// The guards of a step, from [`crate::Guard::snapshot`]. The address table is private, so each check
/// names its account by an index that exists.
#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    owners: Vec<Address>,
    delegations: Vec<DelegationRule>,
    addresses: Vec<Address>,
    checks: Vec<AccountCheck>,
}

/// The checks that a step usually writes for each guarded account. A step with more grows the list.
const CHECKS_PER_ACCOUNT: usize = 3;

#[derive(Debug, PartialEq, Eq)]
struct AccountCheck {
    account: u8,
    check: Check,
}

impl Snapshot {
    /// A delegation rule reads every account in the table, so with any rule every account of
    /// `before` enters it. A new account that ends delegated then cannot escape the rule.
    pub(crate) fn new(
        owners: Vec<Address>,
        delegations: Vec<DelegationRule>,
        before: &[GuardedAccount<'_>],
    ) -> Result<Self, GuardError> {
        let checks = Vec::with_capacity(before.len().saturating_mul(CHECKS_PER_ACCOUNT));
        let mut snapshot = Self { owners, delegations, addresses: Vec::with_capacity(before.len()), checks };

        if !snapshot.delegations.is_empty() {
            before.iter().try_for_each(|account| snapshot.index(&account.address).map(|_| ()))?;
        }

        Ok(snapshot)
    }

    pub(crate) fn push(&mut self, address: &Address, check: Check) -> Result<(), GuardError> {
        let account = self.index(address)?;
        self.checks.push(AccountCheck { account, check });

        Ok(())
    }

    /// The index of `address` among the addresses, which adds it when it is new.
    pub(crate) fn index(&mut self, address: &Address) -> Result<u8, GuardError> {
        let index = match self.addresses.iter().position(|known| known == address) {
            Some(index) => index,
            None => {
                self.addresses.push(*address);
                self.addresses.len().saturating_sub(1)
            }
        };

        u8::try_from(index).map_err(|_| GuardError::Overflow)
    }

    /// The account at `index` among the addresses, from `after`.
    fn account<'v, 'b>(&self, index: u8, after: &'v [GuardedAccount<'b>]) -> Option<&'v GuardedAccount<'b>> {
        let address = self.addresses.get(usize::from(index))?;

        after.iter().find(|account| account.address == *address)
    }

    pub(crate) fn owners(&self) -> &[Address] {
        &self.owners
    }

    /// What a new token account of `identity` may delegate: nothing without a rule.
    pub(crate) fn delegation_for(&self, identity: TokenIdentity) -> DelegationState {
        self.delegations
            .iter()
            .find(|rule| rule.matches(identity))
            .map_or(DelegationState::None, |rule| rule.requirement)
    }

    fn delegation_holds(&self, rule: &DelegationRule, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let mut matched = false;

        for address in &self.addresses {
            let account = after.iter().find(|account| account.address == *address).ok_or(GuardError::Violated)?;
            let Some(token) =
                account.token().filter(|token| token.identity().is_some_and(|identity| rule.matches(identity)))
            else {
                continue;
            };

            if !token.delegation().is_some_and(|state| state.meets(rule.requirement)) {
                return Err(GuardError::Violated);
            }

            matched = true;
        }

        if matched {
            Ok(())
        } else {
            Err(GuardError::Violated)
        }
    }

    /// Fails unless every check holds for `after`, the guarded accounts after the span. A check of
    /// an account that `after` lacks fails.
    pub fn holds(&self, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let checked = self.checks.iter().all(|AccountCheck { account, check }| {
            self.account(*account, after).is_some_and(|account| check.holds(account, self, after))
        });

        if !checked {
            return Err(GuardError::Violated);
        }

        self.delegations.iter().try_for_each(|rule| self.delegation_holds(rule, after))
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use intents_engine::token::{Delegation, TokenProgram};

    fn account(lamports: u64, data: &[u8]) -> GuardedAccount<'_> {
        GuardedAccount { address: Address([1; 32]), owner: intents_spec::chain::token::TOKEN_PROGRAM, lamports, data }
    }

    /// A token account that holds 500.
    fn token_data() -> [u8; 165] {
        let mut data = [0u8; 165];
        data[64..72].copy_from_slice(&500u64.to_le_bytes());

        data
    }

    fn empty() -> Snapshot {
        Snapshot::new(Vec::new(), Vec::new(), &[]).unwrap()
    }

    fn holds(check: Check, account: &GuardedAccount<'_>) -> bool {
        check.holds(account, &empty(), &[*account])
    }

    const IDENTITY: TokenIdentity =
        TokenIdentity { program: TokenProgram::Spl, mint: Address([0; 32]), authority: Address([0; 32]) };

    #[test]
    fn a_closed_account_reads_as_a_zero_balance() {
        let data = token_data();
        let closed = account(0, &data);
        let holding = |floor| Check::TokenHolding { identity: IDENTITY, floor };

        assert!(holds(holding(0), &closed));
        assert!(holds(holding(-500), &closed));
        assert!(!holds(holding(1), &closed));
        assert!(holds(Check::TokenBytes { offset: 32, bytes: vec![9; 32] }, &closed));
        assert!(!holds(holding(0), &account(1, &[])));

        let emptied = account(0, &[]);
        assert!(holds(Check::TokenBytes { offset: 32, bytes: vec![9; 32] }, &emptied));
        assert!(!holds(Check::Bytes { offset: 32, bytes: vec![9; 32] }, &emptied));
    }

    #[test]
    fn an_open_account_compares_its_identity_and_amount() {
        let data = token_data();
        let open = account(1, &data);
        let holding = |floor| Check::TokenHolding { identity: IDENTITY, floor };

        assert!(holds(holding(500), &open));
        assert!(!holds(holding(501), &open));

        let mut other_mint = data;
        other_mint[..32].fill(42);
        assert!(!holds(holding(500), &account(1, &other_mint)));

        let mut other_authority = data;
        other_authority[32..64].fill(42);
        assert!(!holds(holding(500), &account(1, &other_authority)));

        let other_program = TokenProgram::Token2022.address();
        let same_bytes_other_program = GuardedAccount { owner: other_program, ..open };
        assert!(!holds(holding(500), &same_bytes_other_program));

        assert!(holds(Check::TokenBytes { offset: 32, bytes: vec![0; 32] }, &open));
        assert!(!holds(Check::Bytes { offset: 160, bytes: vec![0; 8] }, &open));
        assert!(holds(Check::TokenAtMost { offset: 64, max: 500 }, &open));
    }

    #[test]
    fn a_delegate_can_only_keep_or_reduce_its_allowance() {
        let delegate = |allowance| DelegationState::Some(Delegation { delegate: Address([5; 32]), allowance });
        let check = || Check::DelegateWithin { before: delegate(50) };

        for allowance in [0u64, 49, 50, 51] {
            let mut data = token_data();
            data[72] = 1;
            data[76..108].fill(5);
            data[121..129].copy_from_slice(&allowance.to_le_bytes());

            assert_eq!(holds(check(), &account(1, &data)), allowance <= 50);
        }

        assert!(holds(check(), &account(1, &token_data())));
    }

    /// A wrapped SOL account's lamports include its token amount. The single-account floor reads
    /// the raw lamports, and the sum reads only the SOL outside the token amount.
    #[test]
    fn the_lamport_floor_and_the_lamport_sum_read_wrapped_sol_differently() {
        let mut native = token_data();
        native[109] = 1;
        let wrapped = account(600, &native);

        assert!(holds(Check::LamportsAtLeast { floor: 600 }, &wrapped));
        assert!(!holds(Check::LamportSumAtLeast { floor: 600, others: Vec::new() }, &wrapped));
        assert!(holds(Check::LamportSumAtLeast { floor: 100, others: Vec::new() }, &wrapped));
    }

    /// With a delegation rule, the table holds every account before the span, even one with no
    /// check, so an account that ends delegated meets the rule.
    #[test]
    fn a_delegation_rule_indexes_every_account() {
        let rule =
            DelegationRule { owner: Address([2; 32]), mint: Address([3; 32]), requirement: DelegationState::None };
        let before = [account(1, &[]), GuardedAccount { address: Address([7; 32]), ..account(1, &[]) }];
        let snapshot = Snapshot::new(Vec::new(), vec![rule], &before).unwrap();

        assert_eq!(snapshot.addresses, [Address([1; 32]), Address([7; 32])]);
        assert!(empty().addresses.is_empty());
    }
}
