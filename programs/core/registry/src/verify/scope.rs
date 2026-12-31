//! A principal's scope: which scope governs it, and whether that scope allows an intent.

use alloc::vec::Vec;
use core::cmp::Ordering;
use intents_spec::{BaseType, Interface, ValueRef, ValueType};

use anchor_lang::prelude::*;
use intents_builder::account::is_uninitialized;
use intents_engine::Recipe;
use intents_spec::invocation::cursor::ByteCursor;
use intents_spec::registry::labels::{BookLimit, OWN_BOOK_NAME_HASH};
use intents_spec::registry::scope::{
    own_scope_seeds, Enforcement, EntryForm, GuardTarget, ScopeEntry, ScopeKind, ScopeLimit, ScopeOp,
};
use intents_spec::registry::scope_rule::candidate_keys;
use intents_spec::wire::{Checked, IndexSet, Inputs};
use intents_spec::{Address as SpecAddress, InputV1, MessageAge};

use crate::error::RegistryError;
use crate::state::index::ReleaseCutoff;
use crate::state::labels::{self, LabelsAccount};
use crate::state::scope::ScopeAccount;
use crate::state::{spec_address, MaybeCreated, ProgramHasher};
use crate::verify::chained::ChainedMask;

/// The own label book of a step's principal, which an `in label book` limit reads. `book` names it
/// among `accounts`.
#[derive(Clone, Copy)]
pub struct LabelBook<'a> {
    pub owner: &'a SpecAddress,
    pub book: Option<&'a Address>,
    pub accounts: &'a [AccountView],
}

impl LabelBook<'_> {
    /// Whether the principal's own book holds `address` with the kind that `kind` names
    /// ([`intents_spec::registry::labels::BookLimit`]). No book, or a book of another owner, holds
    /// nothing. `add_labels` creates a book only at the PDA of its owner and name hash.
    fn holds(&self, address: &SpecAddress, kind: &[u8; 32]) -> Result<bool> {
        let Some(book) = self.book else { return Ok(false) };
        let Some(view) = self.accounts.iter().find(|view| view.address() == book) else { return Ok(false) };
        let MaybeCreated::Existing(book) = MaybeCreated::<LabelsAccount>::load(*view)? else { return Ok(false) };
        let list = labels::list(&book)?;
        let own = list.header.owner == *self.owner && list.header.name_hash == OWN_BOOK_NAME_HASH;

        Ok(own && list.holds_with_kind(address, kind))
    }
}

/// The scope that rules a principal: its own scope, or the scope that its own scope follows. It is
/// parsed once, and it borrows the scope account until it drops.
pub struct Governing {
    scope: ScopeAccount,
    cutoff: ReleaseCutoff,
}

/// How its scope binds a principal. An own scope binds from the first change that its authority
/// signs. Before that change it follows no scope and names no guard.
pub enum Binding {
    /// The own scope PDA is an empty System account.
    Unscoped,
    Unenforced(Governing),
    Enforced(Governing),
    Guarded(Governing, Vec<GuardTarget>),
}

impl Governing {
    pub fn view(&self) -> AccountView {
        *self.scope.account()
    }

    pub fn address(&self) -> SpecAddress {
        spec_address(self.scope.address())
    }

    pub fn maximum_age(&self) -> Result<MessageAge> {
        Ok(MessageAge::try_from(self.scope.maximum_age.get()).map_err(|_| RegistryError::InvalidScope)?)
    }

    pub fn cutoff(&self) -> ReleaseCutoff {
        self.cutoff
    }

    pub fn scope(&self) -> &ScopeAccount {
        &self.scope
    }

    /// The scope, once `cutoff` refuses each release that the scope's minimum ages refuse.
    pub fn within(self, cutoff: ReleaseCutoff) -> Result<ScopeAccount> {
        require!(cutoff.covers(self.cutoff), RegistryError::VersionTooNew);

        Ok(self.scope)
    }
}

impl Binding {
    /// The scope that a signed text applies, whatever its enforcement.
    pub fn governing(&self) -> Result<&Governing> {
        match self {
            Self::Unscoped => Err(RegistryError::ScopeMissing.into()),
            Self::Unenforced(governing) | Self::Enforced(governing) | Self::Guarded(governing, _) => Ok(governing),
        }
    }

    /// The scope that `execute` applies. An unenforced scope binds nothing yet.
    pub fn enforced(&self) -> Option<&Governing> {
        match self {
            Self::Unscoped | Self::Unenforced(_) => None,
            Self::Enforced(governing) | Self::Guarded(governing, _) => Some(governing),
        }
    }
}

/// How its own scope binds a principal. `None` is a principal whose own scope PDA is an empty System
/// account, and `find` looks an address up among the accounts of the call.
/// A followed scope governs by its own entries, guards and maximum age. The scope that it follows
/// governs only its own principal, so a change of it never stops a follower. The enforcement comes
/// from the own scope, because the authority of the follower signed the link.
pub fn binding(own: Option<OwnScope>, find: impl Fn(&SpecAddress) -> Option<AccountView>) -> Result<Binding> {
    let Some(OwnScope(own)) = own else { return Ok(Binding::Unscoped) };
    let enforcement = own.enforcement().map_err(|_| RegistryError::InvalidScope)?;
    let scope = match own.follows() {
        None => own,
        Some(followed) => ScopeAccount::load(find(&followed).ok_or(RegistryError::ScopeMissing)?)?,
    };

    let guards = scope.guards().map_err(|_| RegistryError::InvalidScope)?.to_vec();
    let cutoff = ReleaseCutoff::of(scope.minimum_version_age_seconds.get(), scope.minimum_builder_age_slots.get())?;
    let governing = Governing { scope, cutoff };

    match (enforcement, guards.is_empty()) {
        (Enforcement::Unenforced, true) => Ok(Binding::Unenforced(governing)),
        (Enforcement::Unenforced, false) => Err(RegistryError::InvalidScope.into()),
        (Enforcement::Enforced, true) => Ok(Binding::Enforced(governing)),
        (Enforcement::Enforced, false) => Ok(Binding::Guarded(governing, guards)),
    }
}

/// A principal's own scope, known by what the registry wrote in it. The registry creates a scope
/// account only at its PDA, and only `create_own_scope` writes `ScopeKind::Own`, with the owner as
/// `creator`, at the owner's own scope PDA. No instruction changes `kind` or `creator` later. So a
/// registry scope of kind `Own` whose creator is the principal is the account at the principal's own
/// scope PDA, and its address needs no derivation.
pub struct OwnScope(ScopeAccount);

impl OwnScope {
    /// The own scope of `principal` in `account`, which the call passes in the place of that scope.
    /// `None` when `account` is the empty System account at the own scope PDA.
    pub fn stated(principal: &SpecAddress, account: AccountView) -> Result<Option<Self>> {
        if is_uninitialized(&account) {
            require!(spec_address(account.address()) == own_scope_address(principal)?, RegistryError::ScopeMissing);

            return Ok(None);
        }

        Self::check(principal, account).map(Some)
    }

    /// The own scope of `principal` at its PDA, for a call that does not state where it passes it.
    pub fn at_its_address(
        principal: &SpecAddress,
        find: impl Fn(&SpecAddress) -> Option<AccountView>,
    ) -> Result<Option<Self>> {
        let account = find(&own_scope_address(principal)?).ok_or(RegistryError::ScopeMissing)?;

        match is_uninitialized(&account) {
            true => Ok(None),
            false => Self::check(principal, account).map(Some),
        }
    }

    fn check(principal: &SpecAddress, account: AccountView) -> Result<Self> {
        let scope = ScopeAccount::load(account)?;
        let own = scope.kind() == Ok(ScopeKind::Own) && scope.creator == *principal;
        require!(own, RegistryError::ScopeMissing);

        Ok(Self(scope))
    }
}

fn own_scope_address(principal: &SpecAddress) -> Result<SpecAddress> {
    let address = intents_engine::find_program_address(&own_scope_seeds(principal), &spec_address(&crate::ID));

    Ok(address.ok_or(RegistryError::InvalidScope)?)
}

/// Fails unless the scope allows the recipe. Every restriction of a candidate key must hold, and
/// then one allow entry must permit the step. No limit holds on a private input, because the bundle
/// hides its value, or on a chained input, because the text is signed before its amount is known.
pub fn check(scope: &ScopeAccount, recipe: &Recipe<'_>, chained: ChainedMask, book: &LabelBook<'_>) -> Result<()> {
    let implementation = recipe.implementation();
    let private = recipe.private_inputs().map_err(|_| RegistryError::OutOfScope)?;
    let mut step = ScopedStep { recipe, unknown: private.union(chained.0), book, input_keys: Vec::new() };
    let keys = || candidate_keys::<ProgramHasher>(implementation.id(), recipe.interface().id());

    let entries = scope.as_slice();
    let (allows, restrictions) = entries.split_at(entries.partition_point(ScopeEntry::allows));
    if restrictions.is_empty() {
        return step.permitted(allows, keys());
    }

    let keys: Vec<[u8; 32]> = keys().collect();
    for restriction in keys.iter().flat_map(|key| with_key(restrictions, *key)) {
        require!(step.holds(restriction)?, RegistryError::OutOfScope);
    }

    step.permitted(allows, keys.into_iter())
}

/// The entries of `key` in `entries`, which are sorted by key.
fn with_key(entries: &[ScopeEntry], key: [u8; 32]) -> impl Iterator<Item = &ScopeEntry> {
    let start = entries.partition_point(|entry| entry.key < key);

    entries.get(start..).unwrap_or_default().iter().take_while(move |entry| entry.key == key)
}

/// A step as the scope check reads it. `unknown` holds the inputs whose values no limit can read.
struct ScopedStep<'s> {
    recipe: &'s Recipe<'s>,
    unknown: IndexSet<Inputs>,
    book: &'s LabelBook<'s>,
    /// The SHA-256 of the first input names, in input order. A limit hashes a name once for the step.
    input_keys: Vec<[u8; 32]>,
}

impl ScopedStep<'_> {
    /// Fails unless an allow entry of one of `keys` holds for the step.
    fn permitted(&mut self, allows: &[ScopeEntry], keys: impl Iterator<Item = [u8; 32]>) -> Result<()> {
        for key in keys {
            for allow in with_key(allows, key) {
                if self.holds(allow)? {
                    return Ok(());
                }
            }
        }

        Err(RegistryError::OutOfScope.into())
    }

    /// Whether the step holds the limits of `entry`. A deny never holds.
    fn holds(&mut self, entry: &ScopeEntry) -> Result<bool> {
        match entry.form().map_err(|_| RegistryError::InvalidScope)? {
            EntryForm::Allow(limits) | EntryForm::Limit(limits) => self.matches(limits),
            EntryForm::Deny => Ok(false),
        }
    }

    /// Each limit is checked against the input that it names. A limit that names no input fails the
    /// entry.
    fn matches(&mut self, limits: &[ScopeLimit]) -> Result<bool> {
        if limits.is_empty() {
            return Ok(true);
        }

        let interface = self.recipe.interface();
        let Ok(inputs) = interface.inputs() else { return Ok(false) };
        let mut limits_found: usize = 0;

        for (index, input) in (0u8..).zip(inputs) {
            let key = match self.input_keys.get(usize::from(index)) {
                Some(key) => *key,
                None => {
                    let Ok(name) = interface.text(input.name) else { return Ok(false) };
                    let key = anchor_lang::sha256(name);
                    self.input_keys.push(key);

                    key
                }
            };

            for limit in limits.iter().filter(|limit| limit.input == key) {
                limits_found = limits_found.saturating_add(1);

                let found = FoundInput { index, input };
                if !holds_limit(self.recipe, found, limit, limits, self.unknown, self.book)? {
                    return Ok(false);
                }
            }

            if limits_found == limits.len() {
                return Ok(true);
            }
        }

        Ok(false)
    }
}

fn holds_limit(
    recipe: &Recipe<'_>,
    found: FoundInput<'_>,
    limit: &ScopeLimit,
    limits: &[ScopeLimit],
    unknown: IndexSet<Inputs>,
    book: &LabelBook<'_>,
) -> Result<bool> {
    let input = intents_spec::Index::<Inputs>::new(found.index);
    if unknown.contains(input) {
        return Ok(false);
    }

    let held = recipe.intent().input(input.into()).map_err(|_| RegistryError::InvalidScopeLimit)?;
    let Some(held) = found.input.present(held) else { return Ok(false) };
    let kind = found.input.value_type().map_err(|_| RegistryError::InvalidScopeLimit)?;
    if limit.value_type() != Ok(kind) {
        return Ok(false);
    }

    let actual = canonical_value(kind, held)?;
    let op = limit.op().map_err(|_| RegistryError::InvalidScopeLimit)?;
    if op == ScopeOp::InLabelBook {
        return book.holds(&SpecAddress(actual), &limit.value);
    }

    if op != ScopeOp::Equal && require_mint_limit(recipe.interface(), found.input, limits).is_err() {
        return Ok(false);
    }

    Ok(holds(op, compare(kind, &actual, &limit.value)?))
}

const LABEL_BOOK_INPUT: ValueType = ValueType { base: BaseType::Address, array: false };

pub fn validate_limits(interface: &Interface<'_>, limits: &[ScopeLimit]) -> Result<()> {
    for limit in limits {
        let input = find_input(interface, &limit.input)?.input;
        let kind = input.value_type().map_err(|_| RegistryError::InvalidScopeLimit)?;
        let op = limit.op().map_err(|_| RegistryError::InvalidScopeLimit)?;
        require!(limit.value_type() == Ok(kind), RegistryError::InvalidScopeLimit);
        if let Some(len) = kind.fixed_len() {
            let bytes = limit.value.get(..len).ok_or(RegistryError::InvalidScopeLimit)?;
            require!(canonical_value(kind, bytes)? == limit.value, RegistryError::InvalidScopeLimit);
        }

        match op {
            ScopeOp::Equal => (),
            ScopeOp::InLabelBook => {
                let named = BookLimit::parse(&limit.value).is_ok();
                require!(kind == LABEL_BOOK_INPUT && named, RegistryError::InvalidScopeLimit)
            }
            ScopeOp::Less | ScopeOp::AtMost | ScopeOp::Greater | ScopeOp::AtLeast => {
                require!(!kind.array && kind.base.integer_len().is_some(), RegistryError::InvalidScopeLimit);
                require_mint_limit(interface, input, limits)?;
            }
        }
    }

    Ok(())
}

fn require_mint_limit(interface: &Interface<'_>, input: &InputV1, limits: &[ScopeLimit]) -> Result<()> {
    let mint = input.amount_mint().map_err(|_| RegistryError::InvalidScopeLimit)?;
    match mint {
        ValueRef::None(_) | ValueRef::Address(_) => Ok(()),
        ValueRef::Input(input) => {
            let inputs = interface.inputs().map_err(|_| RegistryError::InvalidScopeLimit)?;
            let mint = inputs.get(usize::from(input)).ok_or(RegistryError::InvalidScopeLimit)?;
            let name = interface.text(mint.name).map_err(|_| RegistryError::InvalidScopeLimit)?;
            let key = anchor_lang::sha256(name);
            require!(
                limits.iter().any(|limit| limit.input == key && limit.op == Checked::new(ScopeOp::Equal)),
                RegistryError::InvalidScopeLimit
            );

            Ok(())
        }
        ValueRef::Output(_)
        | ValueRef::Payer(_)
        | ValueRef::Account(_)
        | ValueRef::Literal(_)
        | ValueRef::ImplementationAddress(_)
        | ValueRef::ImplementationLiteral(_)
        | ValueRef::Bumps(_)
        | ValueRef::NestedCall(_)
        | ValueRef::ImplementationInput(_) => Err(RegistryError::InvalidScopeLimit.into()),
    }
}

struct FoundInput<'a> {
    index: u8,
    input: &'a InputV1,
}

fn find_input<'a>(interface: &Interface<'a>, hash: &[u8; 32]) -> Result<FoundInput<'a>> {
    let inputs = interface.inputs().map_err(|_| RegistryError::InvalidScopeLimit)?;
    for (index, input) in (0u8..).zip(inputs) {
        let name = interface.text(input.name).map_err(|_| RegistryError::InvalidScopeLimit)?;
        if &anchor_lang::sha256(name) == hash {
            return Ok(FoundInput { index, input });
        }
    }

    Err(RegistryError::InvalidScopeLimit.into())
}

fn canonical_value(kind: ValueType, bytes: &[u8]) -> Result<[u8; 32]> {
    if let Some(len) = kind.fixed_len() {
        require!(bytes.len() == len, RegistryError::InvalidScopeLimit);
        require!(kind.base != BaseType::Bool || matches!(bytes, [0] | [1]), RegistryError::InvalidScopeLimit);
        let mut value = [0; 32];
        value.get_mut(..len).ok_or(RegistryError::InvalidScopeLimit)?.copy_from_slice(bytes);

        return Ok(value);
    }

    if !kind.array && matches!(kind.base, BaseType::String | BaseType::Bytes | BaseType::StatedIntent) {
        let mut cursor = ByteCursor::new(bytes, RegistryError::InvalidScopeLimit);
        let value = cursor.u32_vec()?;
        require!(cursor.rest().is_empty(), RegistryError::InvalidScopeLimit);

        return Ok(anchor_lang::sha256(value));
    }

    Ok(anchor_lang::sha256(bytes))
}

/// An `in label book` limit compares no value, so no order holds it.
fn holds(op: ScopeOp, order: Ordering) -> bool {
    match op {
        ScopeOp::Equal => order.is_eq(),
        ScopeOp::Less => order.is_lt(),
        ScopeOp::AtMost => order.is_le(),
        ScopeOp::Greater => order.is_gt(),
        ScopeOp::AtLeast => order.is_ge(),
        ScopeOp::InLabelBook => false,
    }
}

fn compare(kind: ValueType, first: &[u8; 32], second: &[u8; 32]) -> Result<Ordering> {
    let Some(len) = kind.base.integer_len().filter(|_| !kind.array) else { return Ok(first.cmp(second)) };
    let first = first.get(..len).ok_or(RegistryError::InvalidScopeLimit)?;
    let second = second.get(..len).ok_or(RegistryError::InvalidScopeLimit)?;
    let negative = |bytes: &[u8]| kind.base.is_signed() && bytes.last().is_some_and(|byte| byte & 0x80 != 0);

    Ok(negative(second).cmp(&negative(first)).then_with(|| first.iter().rev().cmp(second.iter().rev())))
}

pub fn tightens(old: &[ScopeLimit], new: &[ScopeLimit]) -> Result<bool> {
    for limit in old {
        let op = limit.op().map_err(|_| RegistryError::InvalidScopeLimit)?;
        let kind = limit.value_type().map_err(|_| RegistryError::InvalidScopeLimit)?;
        if !has_stronger_limit(limit, op, kind, new)? {
            return Ok(false);
        }
    }

    Ok(true)
}

/// An `in label book` limit of any kind is implied by one of any kind or of a named kind.
fn has_stronger_limit(limit: &ScopeLimit, op: ScopeOp, kind: ValueType, new: &[ScopeLimit]) -> Result<bool> {
    let any_kind = op == ScopeOp::InLabelBook && limit.value == [0; 32];

    for other in new.iter().filter(|other| other.input == limit.input && other.value_type == limit.value_type) {
        let new_op = other.op().ok();
        if implies(op, new_op, compare(kind, &other.value, &limit.value)?)
            || (any_kind && new_op == Some(ScopeOp::InLabelBook))
        {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Whether the new limit allows no value that the old limit refuses. `order` compares the new
/// limit's value with the old limit's value. Two `in label book` limits name the same kind when
/// their values are equal.
fn implies(old: ScopeOp, new: Option<ScopeOp>, order: Ordering) -> bool {
    let Some(new) = new else { return false };

    match (old, new) {
        (old, ScopeOp::Equal) => holds(old, order),
        (ScopeOp::Less, ScopeOp::Less) | (ScopeOp::AtMost, ScopeOp::AtMost | ScopeOp::Less) => order.is_le(),
        (ScopeOp::Less, ScopeOp::AtMost) => order.is_lt(),
        (ScopeOp::Greater, ScopeOp::Greater) | (ScopeOp::AtLeast, ScopeOp::AtLeast | ScopeOp::Greater) => order.is_ge(),
        (ScopeOp::Greater, ScopeOp::AtLeast) => order.is_gt(),
        (ScopeOp::InLabelBook, ScopeOp::InLabelBook) => order.is_eq(),
        (ScopeOp::Equal, ScopeOp::Less | ScopeOp::AtMost | ScopeOp::Greater | ScopeOp::AtLeast)
        | (ScopeOp::Less | ScopeOp::AtMost, ScopeOp::Greater | ScopeOp::AtLeast)
        | (ScopeOp::Greater | ScopeOp::AtLeast, ScopeOp::Less | ScopeOp::AtMost)
        | (ScopeOp::InLabelBook, ScopeOp::Less | ScopeOp::AtMost | ScopeOp::Greater | ScopeOp::AtLeast)
        | (
            ScopeOp::Equal | ScopeOp::Less | ScopeOp::AtMost | ScopeOp::Greater | ScopeOp::AtLeast,
            ScopeOp::InLabelBook,
        ) => false,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const INTEGERS: [BaseType; 10] = [
        BaseType::U8,
        BaseType::U16,
        BaseType::U32,
        BaseType::U64,
        BaseType::U128,
        BaseType::I8,
        BaseType::I16,
        BaseType::I32,
        BaseType::I64,
        BaseType::I128,
    ];
    const OPS: [ScopeOp; 5] = [ScopeOp::Equal, ScopeOp::Less, ScopeOp::AtMost, ScopeOp::Greater, ScopeOp::AtLeast];

    fn integer() -> impl Strategy<Value = ValueType> {
        proptest::sample::select(INTEGERS.to_vec()).prop_map(|base| ValueType { base, array: false })
    }

    fn op() -> impl Strategy<Value = ScopeOp> {
        proptest::sample::select(OPS.to_vec())
    }

    fn value() -> impl Strategy<Value = [u8; 32]> {
        proptest::array::uniform32(any::<u8>())
    }

    fn widen_8(kind: ValueType, value: &[u8; 32]) -> i128 {
        let len = kind.base.integer_len().unwrap();
        let negative = kind.base.is_signed() && value[..len].last().is_some_and(|byte| byte & 0x80 != 0);
        let fill = if negative { 0xff } else { 0 };
        let mut wide = [fill; 16];
        wide[..len].copy_from_slice(&value[..len]);

        i128::from_le_bytes(wide)
    }

    /// Orders two values with the language's own integer types.
    fn oracle(kind: ValueType, first: &[u8; 32], second: &[u8; 32]) -> Ordering {
        let wide = |value: &[u8; 32]| <[u8; 16]>::try_from(&value[..16]).unwrap();

        match kind.base {
            BaseType::U128 => u128::from_le_bytes(wide(first)).cmp(&u128::from_le_bytes(wide(second))),
            BaseType::I128 => i128::from_le_bytes(wide(first)).cmp(&i128::from_le_bytes(wide(second))),
            BaseType::U8
            | BaseType::U16
            | BaseType::U32
            | BaseType::U64
            | BaseType::I8
            | BaseType::I16
            | BaseType::I32
            | BaseType::I64 => widen_8(kind, first).cmp(&widen_8(kind, second)),
            BaseType::Bool
            | BaseType::Address
            | BaseType::Mint
            | BaseType::String
            | BaseType::Bytes
            | BaseType::Intent
            | BaseType::StatedIntent => first.cmp(second),
        }
    }

    fn limit(kind: ValueType, op: ScopeOp, value: [u8; 32]) -> ScopeLimit {
        ScopeLimit {
            input: [7; 32],
            value,
            op: Checked::new(op),
            value_type: Checked::new(kind),
            reserved: intents_spec::wire::Reserved::ZERO,
        }
    }

    fn is_upper_bound(op: ScopeOp) -> bool {
        matches!(op, ScopeOp::Less | ScopeOp::AtMost)
    }

    proptest! {
        #[test]
        fn compare_agrees_with_integer_order(kind in integer(), first in value(), second in value()) {
            prop_assert_eq!(compare(kind, &first, &second).unwrap(), oracle(kind, &first, &second));
        }

        #[test]
        fn compare_is_antisymmetric(kind in integer(), first in value(), second in value()) {
            prop_assert_eq!(compare(kind, &first, &second).unwrap(), compare(kind, &second, &first).unwrap().reverse());
            prop_assert_eq!(compare(kind, &first, &first).unwrap(), Ordering::Equal);
        }

        #[test]
        fn compare_orders_other_types_by_bytes(base in proptest::sample::select(vec![BaseType::Bool, BaseType::Address, BaseType::String]), first in value(), second in value()) {
            let kind = ValueType { base, array: false };
            prop_assert_eq!(compare(kind, &first, &second).unwrap(), first.cmp(&second));

            let array = ValueType { base: BaseType::U64, array: true };
            prop_assert_eq!(compare(array, &first, &second).unwrap(), first.cmp(&second));
        }

        #[test]
        fn holds_agrees_with_compare(kind in integer(), op in op(), first in value(), second in value()) {
            let order = oracle(kind, &first, &second);
            let expected = match op {
                ScopeOp::Equal => order.is_eq(),
                ScopeOp::Less => order.is_lt(),
                ScopeOp::AtMost => order.is_le(),
                ScopeOp::Greater => order.is_gt(),
                ScopeOp::AtLeast => order.is_ge(),
                ScopeOp::InLabelBook => false,
            };
            prop_assert_eq!(holds(op, compare(kind, &first, &second).unwrap()), expected);
        }

        #[test]
        fn a_limit_tightens_itself(kind in integer(), op in op(), first in value()) {
            let limits = [limit(kind, op, first)];
            prop_assert!(tightens(&limits, &limits).unwrap());
        }

        #[test]
        fn a_looser_limit_of_the_same_operator_does_not_tighten(
            kind in integer(),
            op in op().prop_filter("a bound", |op| *op != ScopeOp::Equal),
            first in value(),
            second in value(),
        ) {
            let order = oracle(kind, &first, &second);
            prop_assume!(order.is_ne());
            let (low, high) = if order.is_lt() { (first, second) } else { (second, first) };
            let (old, looser, tighter) = match is_upper_bound(op) {
                true => (low, high, low),
                false => (high, low, high),
            };

            prop_assert!(!tightens(&[limit(kind, op, old)], &[limit(kind, op, looser)]).unwrap());
            prop_assert!(tightens(&[limit(kind, op, old)], &[limit(kind, op, tighter)]).unwrap());
        }

        #[test]
        fn an_equal_limit_tightens_a_bound_that_holds_for_it(kind in integer(), op in op(), first in value(), second in value()) {
            let order = oracle(kind, &second, &first);
            let tightened = tightens(&[limit(kind, op, first)], &[limit(kind, ScopeOp::Equal, second)]).unwrap();

            prop_assert_eq!(tightened, holds(op, order));
        }
    }

    #[test]
    fn a_strict_bound_is_not_tightened_by_the_same_value_with_a_loose_bound() {
        let kind = ValueType { base: BaseType::U64, array: false };
        let mut five = [0; 32];
        five[0] = 5;

        assert!(!tightens(&[limit(kind, ScopeOp::Less, five)], &[limit(kind, ScopeOp::AtMost, five)]).unwrap());
        assert!(tightens(&[limit(kind, ScopeOp::AtMost, five)], &[limit(kind, ScopeOp::Less, five)]).unwrap());
        assert!(!tightens(&[limit(kind, ScopeOp::Greater, five)], &[limit(kind, ScopeOp::AtLeast, five)]).unwrap());
        assert!(tightens(&[limit(kind, ScopeOp::AtLeast, five)], &[limit(kind, ScopeOp::Greater, five)]).unwrap());
    }

    /// An `==` limit can admit an address that the book does not hold, so only another `in label
    /// book` limit tightens one.
    #[test]
    fn only_an_in_label_book_limit_tightens_another() {
        let address = ValueType { base: BaseType::Address, array: false };
        let book = limit(address, ScopeOp::InLabelBook, [0; 32]);
        let equal = limit(address, ScopeOp::Equal, [3; 32]);

        assert!(tightens(&[book], &[book]).unwrap());
        assert!(!tightens(&[book], &[equal]).unwrap());
        assert!(!tightens(&[equal], &[book]).unwrap());
        assert!(tightens(&[], &[book]).unwrap());
    }

    /// A named kind admits a part of the entries that any kind admits, so it tightens a limit of any
    /// kind. Only the same kind tightens a named kind.
    #[test]
    fn a_named_kind_tightens_only_any_kind_and_itself() {
        let address = ValueType { base: BaseType::Address, array: false };
        let book = |kind: BookLimit<'_>| limit(address, ScopeOp::InLabelBook, kind.value().unwrap());
        let [any, wallet, multisig] =
            [BookLimit::AnyKind, BookLimit::Kind("wallet"), BookLimit::Kind("multisig")].map(book);

        assert!(tightens(&[any], &[wallet]).unwrap());
        assert!(tightens(&[wallet], &[wallet]).unwrap());
        assert!(!tightens(&[wallet], &[any]).unwrap());
        assert!(!tightens(&[wallet], &[multisig]).unwrap());
        assert!(tightens(&[any, wallet], &[wallet]).unwrap());
    }

    #[test]
    fn a_limit_on_another_input_does_not_tighten() {
        let kind = ValueType { base: BaseType::U64, array: false };
        let old = limit(kind, ScopeOp::AtMost, [0; 32]);
        let other = ScopeLimit { input: [8; 32], ..old };

        assert!(!tightens(&[old], &[other]).unwrap());
        assert!(!tightens(&[old], &[]).unwrap());
    }
}
