//! A step's guards with the state that they compare against. A snapshot owns the values from before
//! the span, because a program cannot hold a borrow of an account across a CPI.

use alloc::boxed::Box;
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

/// One check of one account. A value larger than 16 bytes sits in its own box, so that each check
/// in the snapshot's list stays small.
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
        identity: Box<TokenIdentity>,
        floor: i128,
    },
    /// The bytes at `offset`. A closed account passes, because the lamport guards count where its
    /// lamports went.
    TokenBytes {
        offset: u16,
        bytes: Box<[u8]>,
    },
    /// A ceiling of the integer at `offset`. A closed account passes.
    TokenAtMost {
        offset: u16,
        max: u64,
    },
    NewTokenAccount {
        min: u64,
        identity: Box<TokenIdentity>,
    },
    /// The bytes at `offset`. A closed account fails.
    Bytes {
        offset: u16,
        bytes: Box<[u8]>,
    },
    LamportSumAtLeast(Box<LamportSum>),
    /// An account that held nothing. `kept_owner` is the key that keeps owning it, and `supply`
    /// is the most that it may mint if it ends a mint.
    FreshAccount {
        kept_owner: Option<Box<Address>>,
        supply: u64,
    },
    DelegateWithin {
        before: Box<DelegationState>,
    },
    CoveredNative,
    CoveredDeclared {
        owner: Box<Address>,
        data_len: u16,
        discriminator: Box<[u8]>,
    },
    CoveredLabels {
        lamports: u64,
        identity: Box<[u8]>,
    },
}

/// A floor of the SOL that an account and `others` hold together. `others` holds the position of
/// each other account.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LamportSum {
    pub(crate) floor: i128,
    pub(crate) others: Vec<usize>,
}

/// A check costs 40 bytes in the snapshot's list on Solana, where an `i128` aligns to 8.
#[cfg(target_os = "solana")]
const _: () = assert!(size_of::<Check>() == 32 && size_of::<AccountCheck>() == 40);
#[cfg(all(not(target_os = "solana"), target_pointer_width = "64"))]
const _: () = assert!(size_of::<Check>() == 32 && size_of::<AccountCheck>() == 48);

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
                *account.owner == SYSTEM_PROGRAM && u64::try_from(data.len()).is_ok_and(|len| len == *data_len)
            }
            Self::TokenHolding { floor, .. } if closed => *floor <= 0,
            Self::TokenHolding { identity, floor } => account.token().is_some_and(|token| {
                token.identity() == Some(**identity)
                    && token.balance().is_some_and(|amount| i128::from(amount) >= *floor)
            }),
            Self::TokenBytes { .. } | Self::TokenAtMost { .. } if closed => true,
            Self::TokenBytes { offset, bytes } | Self::Bytes { offset, bytes } => {
                bytes_at(data, *offset, bytes.len()) == Some(&**bytes)
            }
            Self::TokenAtMost { offset, max } => u64_at(data, usize::from(*offset)).is_some_and(|value| value <= *max),
            Self::NewTokenAccount { min, identity } => account.token().is_some_and(|token| {
                token.identity() == Some(**identity)
                    && token.balance().is_some_and(|amount| amount >= *min)
                    && token.close_authority() == Some(None)
                    && token.delegation().is_some_and(|state| state.meets(snapshot.delegation_for(**identity)))
            }),
            Self::LamportSumAtLeast(sum) => {
                let LamportSum { floor, others } = &**sum;
                let other = |at: &usize| snapshot.account(*at, after).map(|other| i128::from(sol_held(other)));
                let sum = others.iter().try_fold(i128::from(sol_held(account)), |sum, at| sum.checked_add(other(at)?));

                sum.is_some_and(|sum| sum >= *floor)
            }
            Self::FreshAccount { kept_owner, supply } => fresh_holds(account, kept_owner.as_deref(), *supply, snapshot),
            Self::DelegateWithin { .. } if closed => true,
            Self::DelegateWithin { before } => account
                .token()
                .and_then(|token| token.delegation())
                .is_some_and(|after| before.permits_reduction_to(after)),
            Self::CoveredNative => native_supported(account),
            Self::CoveredDeclared { owner, data_len, discriminator } => {
                declared_holds(account, **owner, *data_len, discriminator)
            }
            Self::CoveredLabels { lamports, identity } => {
                account.lamports >= *lamports && labels_identity(account) == Some(&**identity)
            }
        }
    }
}

fn bytes_at(data: &[u8], offset: u16, len: usize) -> Option<&[u8]> {
    data.get(usize::from(offset)..)?.get(..len)
}

/// The bytes of `range` in `before`, which a check keeps.
pub(crate) fn kept(before: &GuardedAccount<'_>, range: &Range<u16>) -> Result<Box<[u8]>, GuardError> {
    let bytes = before.data.get(usize::from(range.start)..usize::from(range.end)).ok_or(GuardError::Violated)?;

    Ok(bytes.into())
}

/// The guards of a step, from [`crate::Guard::snapshot`]. A check names its account by its position
/// in the accounts before the span, so the accounts after the span must keep those positions.
#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    owners: Vec<Address>,
    delegations: Vec<DelegationRule>,
    /// The address of each account before the span.
    addresses: Vec<Address>,
    checks: Vec<AccountCheck>,
}

/// A step writes about one check for each guarded account, and a step with few accounts a few more.
/// A step with more grows the list.
const SPARE_CHECKS: usize = 4;

#[derive(Debug, PartialEq, Eq)]
struct AccountCheck {
    at: usize,
    check: Check,
}

impl Snapshot {
    pub(crate) fn new(owners: Vec<Address>, delegations: Vec<DelegationRule>, before: &[GuardedAccount<'_>]) -> Self {
        let checks = Vec::with_capacity(before.len().saturating_add(SPARE_CHECKS));

        Self { owners, delegations, addresses: before.iter().map(|account| *account.address).collect(), checks }
    }

    /// Adds `check` of the account at position `at` before the span.
    pub(crate) fn push(&mut self, at: usize, check: Check) {
        self.checks.push(AccountCheck { at, check });
    }

    /// The account at position `at` in `after`, when it has the address that it had before the span.
    fn account<'v, 'b>(&self, at: usize, after: &'v [GuardedAccount<'b>]) -> Option<&'v GuardedAccount<'b>> {
        let address = self.addresses.get(at)?;

        after.get(at).filter(|account| account.address == address)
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

    /// A delegation rule reads every account before the span, so a new account that ends delegated
    /// cannot escape the rule.
    fn delegation_holds(&self, rule: &DelegationRule, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let mut matched = false;

        for at in 0..self.addresses.len() {
            let account = self.account(at, after).ok_or(GuardError::Violated)?;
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

    /// Fails unless every check holds for `after`, the guarded accounts after the span in their
    /// order before it. `after` may hold more accounts after them. A check of an account that is
    /// not at its position fails.
    pub fn holds(&self, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let checked = self.checks.iter().all(|AccountCheck { at, check }| {
            self.account(*at, after).is_some_and(|account| check.holds(account, self, after))
        });

        if !checked {
            return Err(GuardError::Violated);
        }

        self.delegations.iter().try_for_each(|rule| self.delegation_holds(rule, after))
    }

    #[cfg(test)]
    pub(crate) fn same_checks(&self, other: &Self) -> bool {
        self.checks == other.checks
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::coverage::RemoteBuild;
    use crate::generated::{kinds, KIND_OWNER};
    use crate::guards::{GuardInputs, Scope};
    use intents_engine::token::{
        Delegation, TokenProgram, AMOUNT, CLOSE_AUTHORITY_TAG, DELEGATE_TAG, MINT, OWNER, STATE, TOKEN_2022_PROGRAM,
        TOKEN_PROGRAM,
    };
    use intents_engine::{associated_token_account, Condition, DeclaredKind, Payers};
    use intents_spec::registry::labels::{Labels, LABELS_DISCRIMINATOR};
    use intents_spec::{RecipeKind, REGISTRY_PROGRAM};

    fn account(lamports: u64, data: &[u8]) -> GuardedAccount<'_> {
        GuardedAccount { address: &Address([1; 32]), owner: &intents_spec::chain::token::TOKEN_PROGRAM, lamports, data }
    }

    /// A token account that holds 500.
    fn token_data() -> [u8; 165] {
        let mut data = [0u8; 165];
        data[64..72].copy_from_slice(&500u64.to_le_bytes());

        data
    }

    fn empty() -> Snapshot {
        Snapshot::new(Vec::new(), Vec::new(), &[])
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
        let holding = |floor| Check::TokenHolding { identity: Box::new(IDENTITY), floor };

        assert!(holds(holding(0), &closed));
        assert!(holds(holding(-500), &closed));
        assert!(!holds(holding(1), &closed));
        assert!(holds(Check::TokenBytes { offset: 32, bytes: vec![9; 32].into() }, &closed));
        assert!(!holds(holding(0), &account(1, &[])));

        let emptied = account(0, &[]);
        assert!(holds(Check::TokenBytes { offset: 32, bytes: vec![9; 32].into() }, &emptied));
        assert!(!holds(Check::Bytes { offset: 32, bytes: vec![9; 32].into() }, &emptied));
    }

    #[test]
    fn an_open_account_compares_its_identity_and_amount() {
        let data = token_data();
        let open = account(1, &data);
        let holding = |floor| Check::TokenHolding { identity: Box::new(IDENTITY), floor };

        assert!(holds(holding(500), &open));
        assert!(!holds(holding(501), &open));

        let mut other_mint = data;
        other_mint[..32].fill(42);
        assert!(!holds(holding(500), &account(1, &other_mint)));

        let mut other_authority = data;
        other_authority[32..64].fill(42);
        assert!(!holds(holding(500), &account(1, &other_authority)));

        let other_program = TokenProgram::Token2022.address();
        let same_bytes_other_program = GuardedAccount { owner: &other_program, ..open };
        assert!(!holds(holding(500), &same_bytes_other_program));

        assert!(holds(Check::TokenBytes { offset: 32, bytes: vec![0; 32].into() }, &open));
        assert!(!holds(Check::Bytes { offset: 160, bytes: vec![0; 8].into() }, &open));
        assert!(holds(Check::TokenAtMost { offset: 64, max: 500 }, &open));
    }

    #[test]
    fn a_delegate_can_only_keep_or_reduce_its_allowance() {
        let delegate = |allowance| DelegationState::Some(Delegation { delegate: Address([5; 32]), allowance });
        let check = || Check::DelegateWithin { before: Box::new(delegate(50)) };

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
        assert!(!holds(Check::LamportSumAtLeast(Box::new(LamportSum { floor: 600, others: Vec::new() })), &wrapped));
        assert!(holds(Check::LamportSumAtLeast(Box::new(LamportSum { floor: 100, others: Vec::new() })), &wrapped));
    }

    /// The table holds every account before the span, even one with no check, so an account that
    /// ends delegated meets a delegation rule.
    #[test]
    fn the_table_holds_every_account() {
        let before = [account(1, &[]), GuardedAccount { address: &Address([7; 32]), ..account(1, &[]) }];
        let snapshot = Snapshot::new(Vec::new(), Vec::new(), &before);

        assert_eq!(snapshot.addresses, [Address([1; 32]), Address([7; 32])]);
        assert!(empty().addresses.is_empty());
    }

    /// A check reads its account by position and confirms the address there, so `after` that
    /// reorders or lacks a checked account fails. An account after them changes nothing.
    const HOLDER: Address = Address([2; 32]);
    const HELD_MINT: Address = Address([3; 32]);
    const PAYER: Address = Address([4; 32]);
    const OTHER: Address = Address([9; 32]);
    const RENT: u64 = 2_039_280;

    /// The guards that `conditions` write for `before`, from a remote build when `remote` holds,
    /// evaluated on `after`.
    fn written(
        conditions: &[Condition<'_>],
        remote: bool,
        kinds: &[DeclaredKind<'_>],
        before: &[GuardedAccount<'_>],
        after: &[GuardedAccount<'_>],
    ) -> Result<(), GuardError> {
        let inputs = GuardInputs {
            conditions: conditions.to_vec(),
            owners: Vec::new(),
            remote: RemoteBuild::of(if remote { RecipeKind::Remote } else { RecipeKind::Static }),
            accounts: before,
            recipe: None,
            payers: Payers { fee: &PAYER, rent: &PAYER },
            rent_cap: 0,
            signers: &[],
            created: Vec::new(),
            kinds: kinds.to_vec(),
        };

        inputs.snapshot(Scope::Every)?.holds(after)
    }

    /// An initialized token account of `mint` and `owner` that holds `amount`.
    fn token_of(mint: Address, owner: Address, amount: u64) -> Vec<u8> {
        let mut data = vec![0; 165];
        data[MINT].copy_from_slice(&mint.0);
        data[OWNER].copy_from_slice(&owner.0);
        data[AMOUNT].copy_from_slice(&amount.to_le_bytes());
        data[STATE] = 1;

        data
    }

    /// A token account that a `closes` postcondition closes ends with no lamports, even when its
    /// owner receives as much from elsewhere.
    #[test]
    fn a_closed_token_account_keeps_no_lamports() {
        let closes = Condition::Closes { from: &HOLDER, mint: &HELD_MINT };
        let data = token_of(HELD_MINT, HOLDER, 7);
        let held = GuardedAccount { address: &Address([5; 32]), owner: &TOKEN_PROGRAM, lamports: RENT, data: &data };
        let closed = GuardedAccount { owner: &SYSTEM_PROGRAM, lamports: 0, data: &[], ..held };
        let wallet = |lamports| GuardedAccount { address: &HOLDER, owner: &SYSTEM_PROGRAM, lamports, data: &[] };
        let before = [held, wallet(10)];

        assert_eq!(written(&[closes], false, &[], &before, &[closed, wallet(10 + RENT)]), Ok(()));
        assert_eq!(written(&[closes], false, &[], &before, &[held, wallet(10 + RENT)]), Err(GuardError::Violated));
    }

    /// Each owner receives the lamports of the accounts of its own that a `closes` postcondition
    /// closes, and no more.
    #[test]
    fn each_owner_receives_the_lamports_of_its_own_closed_account() {
        let closes = [
            Condition::Closes { from: &HOLDER, mint: &HELD_MINT },
            Condition::Closes { from: &OTHER, mint: &HELD_MINT },
        ];
        let (held, others) = (token_of(HELD_MINT, HOLDER, 7), token_of(HELD_MINT, OTHER, 7));
        let token = |address, data| GuardedAccount { address, owner: &TOKEN_PROGRAM, lamports: RENT, data };
        let closed = |address| GuardedAccount { address, owner: &SYSTEM_PROGRAM, lamports: 0, data: &[] };
        let wallet = |address, lamports| GuardedAccount { address, owner: &SYSTEM_PROGRAM, lamports, data: &[] };
        let (first, second) = (Address([5; 32]), Address([6; 32]));
        let before = [token(&first, &held), token(&second, &others), wallet(&HOLDER, 10), wallet(&OTHER, 10)];
        let after = |holder, other| [closed(&first), closed(&second), wallet(&HOLDER, holder), wallet(&OTHER, other)];

        assert_eq!(written(&closes, false, &[], &before, &after(10 + RENT, 10 + RENT)), Ok(()));
        assert_eq!(written(&closes, false, &[], &before, &after(10 + 2 * RENT, 10)), Err(GuardError::Violated));
    }

    /// An inflow to an owner with no account of the mint reaches a new associated token account of
    /// that owner, mint and program, with at least the inflow, no close authority and no delegate.
    #[test]
    fn a_new_token_account_holds_the_inflow_and_no_authority() {
        let inflow = Condition::Inflow { to: &HOLDER, mint: &HELD_MINT, min: 100 };
        let ata = associated_token_account(&HOLDER, &HELD_MINT, &TOKEN_PROGRAM).unwrap();
        let absent = GuardedAccount { address: &ata, owner: &SYSTEM_PROGRAM, lamports: 0, data: &[] };
        let holds = |owner: &Address, data: &[u8]| {
            let created = GuardedAccount { address: &ata, owner, lamports: RENT, data };

            written(&[inflow], false, &[], &[absent], &[created])
        };
        let with_key = |tag: Range<usize>| {
            let mut data = token_of(HELD_MINT, HOLDER, 100);
            data[tag.clone()].copy_from_slice(&1u32.to_le_bytes());
            data[tag.end..tag.end + 32].copy_from_slice(&OTHER.0);

            data
        };

        assert_eq!(holds(&TOKEN_PROGRAM, &token_of(HELD_MINT, HOLDER, 100)), Ok(()));
        assert_eq!(holds(&TOKEN_PROGRAM, &token_of(HELD_MINT, HOLDER, 99)), Err(GuardError::Violated));
        assert_eq!(holds(&TOKEN_PROGRAM, &token_of(OTHER, HOLDER, 100)), Err(GuardError::Violated));
        assert_eq!(holds(&TOKEN_PROGRAM, &token_of(HELD_MINT, OTHER, 100)), Err(GuardError::Violated));
        assert_eq!(holds(&TOKEN_2022_PROGRAM, &token_of(HELD_MINT, HOLDER, 100)), Err(GuardError::Violated));
        assert_eq!(holds(&TOKEN_PROGRAM, &with_key(CLOSE_AUTHORITY_TAG)), Err(GuardError::Violated));
        assert_eq!(holds(&TOKEN_PROGRAM, &with_key(DELEGATE_TAG)), Err(GuardError::Violated));
    }

    /// A remote build keeps the owner, the length and the discriminator of an account of a declared
    /// kind, and may change its other bytes.
    #[test]
    fn a_remote_build_keeps_the_layout_of_a_declared_kind() {
        let data = [&[0xaa][..], &[1; 32], &[0, 0, 0, 1], &[2; 32]].concat();
        let vault = GuardedAccount { address: &Address([5; 32]), owner: &KIND_OWNER, lamports: 1, data: &data };
        let holds = |after: GuardedAccount<'_>| written(&[], true, kinds(), &[vault], &[after]);
        let changed = [&[0xaa][..], &[9; 32], &[0, 0, 0, 1], &[9; 32]].concat();
        let longer = [&data[..], &[0]].concat();
        let retagged = [&[0xbb][..], &data[1..]].concat();

        assert_eq!(holds(GuardedAccount { data: &changed, ..vault }), Ok(()));
        assert_eq!(holds(GuardedAccount { owner: &OTHER, ..vault }), Err(GuardError::Violated));
        assert_eq!(holds(GuardedAccount { data: &longer, ..vault }), Err(GuardError::Violated));
        assert_eq!(holds(GuardedAccount { data: &retagged, ..vault }), Err(GuardError::Violated));
    }

    /// A remote build keeps the identity of a label book and does not take its lamports.
    #[test]
    fn a_remote_build_keeps_a_label_books_identity_and_lamports() {
        let book = |authority: Address| {
            [&LABELS_DISCRIMINATOR[..], &authority.0, &HOLDER.0, &[0; 32], &[0; 4], &0u32.to_le_bytes()].concat()
        };
        let (data, other_authority) = (book(HOLDER), book(OTHER));
        let labels =
            GuardedAccount { address: &Address([5; 32]), owner: &REGISTRY_PROGRAM, lamports: RENT, data: &data };
        let holds = |after: GuardedAccount<'_>| written(&[], true, &[], &[labels], &[after]);

        assert!(Labels::parse(&data).is_ok());
        assert_eq!(holds(GuardedAccount { lamports: RENT + 1, ..labels }), Ok(()));
        assert_eq!(holds(GuardedAccount { lamports: RENT - 1, ..labels }), Err(GuardError::Violated));
        assert_eq!(holds(GuardedAccount { data: &other_authority, ..labels }), Err(GuardError::Violated));
    }

    #[test]
    fn a_check_refuses_an_account_out_of_its_position() {
        let first = account(1, &[]);
        let second = GuardedAccount { address: &Address([7; 32]), ..first };
        let third = GuardedAccount { address: &Address([8; 32]), ..first };
        let mut snapshot = Snapshot::new(Vec::new(), Vec::new(), &[first, second]);
        snapshot.push(0, Check::LamportsAtLeast { floor: 1 });
        snapshot.push(1, Check::LamportsAtLeast { floor: 1 });

        assert_eq!(snapshot.holds(&[first, second]), Ok(()));
        assert_eq!(snapshot.holds(&[first, second, third]), Ok(()));
        assert_eq!(snapshot.holds(&[second, first]), Err(GuardError::Violated));
        assert_eq!(snapshot.holds(&[first]), Err(GuardError::Violated));
        assert_eq!(snapshot.holds(&[first, third]), Err(GuardError::Violated));
    }
}
