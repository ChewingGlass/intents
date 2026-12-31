//! The own scope that a text leaves: the scope before it, with the text's intents applied in order
//! as the registry runs them. A loosening of an editable scope with a delay only starts, so it does
//! not change the state. A later text must run it again after the wait.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use intents_client::json::from_base58;
use intents_spec::registry::labels::BookLimit;
use intents_spec::registry::scope::{
    Scope, ScopeEntry, ScopeLimit, ScopeLock, ScopeOp, SCOPE_ENTRY_LEN, SCOPE_HEADER_LEN,
};
use intents_spec::registry::scope_rule::EntryPrefix;
use intents_spec::Address;
use intents_spec::BaseType;

use crate::requests::plan::IntentRequest;

/// A limit of an entry: the SHA-256 of its input's name, its operator, whether its value is zero,
/// the kind that an `in label book` limit names, and the address that an `==` limit fixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HeldLimit {
    pub(super) input: [u8; 32],
    /// `None` for an operator that the registry does not know, which no value passes.
    pub(super) op: Option<ScopeOp>,
    pub(super) zero: bool,
    /// The value of an `in label book` limit (`BookLimit`), and zero for any other operator.
    pub(super) book_kind: [u8; 32],
    /// The address of an `==` limit on an address. `None` for any other limit, and for a value that
    /// the model cannot compare, such as an amount.
    pub(super) fixed: Option<[u8; 32]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HeldEntry {
    pub(super) rule: String,
    pub(super) limits: Vec<HeldLimit>,
    /// The SHA-256 of the stored entry, which names a restriction in a removal.
    pub(super) hash: Option<[u8; 32]>,
}

#[derive(Clone, Debug)]
pub(super) struct ScopeModel {
    pub(super) lock: ScopeLock,
    pub(super) authority: Address,
    pub(super) follows: Option<Address>,
    pub(super) loosen_delay_hours: u16,
    pub(super) allows: Vec<HeldEntry>,
    pub(super) restrictions: Vec<HeldEntry>,
}

/// How the registry treats an update: it applies a tightening at once, delays a loosening of an
/// editable scope, and delays a handover under any delay.
#[derive(Clone, Copy)]
enum Effect {
    Tightens,
    Loosens,
    HandsOver,
}

/// The text names a change of the own scope that this model does not know.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct UnknownChange(pub(super) String);

pub(super) fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// A decimal zero, such as `0` or `0.000`.
fn is_zero(text: &str) -> bool {
    text.starts_with('0') && text.chars().all(|character| character == '0' || character == '.')
}

fn op_of(text: &str) -> Option<ScopeOp> {
    match text {
        "==" => Some(ScopeOp::Equal),
        "<" => Some(ScopeOp::Less),
        "<=" => Some(ScopeOp::AtMost),
        ">" => Some(ScopeOp::Greater),
        ">=" => Some(ScopeOp::AtLeast),
        _ => None,
    }
}

/// The value of `in label book as <kind>`, as the registry's builder writes it. `None` for a text
/// that the builder refuses.
fn book_kind_of_text(rest: &str) -> Option<[u8; 32]> {
    BookLimit(rest.strip_prefix("in label book as ")?).value().ok()
}

/// A limit as a text states it, such as `amount <= 5` or `to in label book as wallet`.
fn limit_of_text(text: &str) -> HeldLimit {
    let (name, rest) = text.trim().split_once(' ').unwrap_or((text, ""));
    let input = sha256(name.as_bytes());
    if rest.starts_with("in label book") {
        let book_kind = book_kind_of_text(rest);
        let op = book_kind.map(|_| ScopeOp::InLabelBook);

        return HeldLimit { input, op, zero: false, book_kind: book_kind.unwrap_or([0; 32]), fixed: None };
    }

    let (op, value) = rest.split_once(' ').unwrap_or((rest, ""));
    let op = op_of(op);
    let fixed = (op == Some(ScopeOp::Equal)).then(|| from_base58(value.trim()).map(|address| address.0)).flatten();

    HeldLimit { input, op, zero: is_zero(value.trim()), book_kind: [0; 32], fixed }
}

/// The address that a stored `==` limit on an address fixes.
fn fixed_address(limit: &ScopeLimit) -> Option<[u8; 32]> {
    let address =
        limit.value_type().is_ok_and(|kind| !kind.array && matches!(kind.base, BaseType::Address | BaseType::Mint));

    (limit.op() == Ok(ScopeOp::Equal) && address).then_some(limit.value)
}

/// An entry's prefix, rule and limits, as a text such as `limit:<rule> where to in label book` states them.
fn entry_of_text(text: &str) -> (EntryPrefix, HeldEntry) {
    let (prefix, rest) = EntryPrefix::split(text.trim());
    let (rule, limits) = rest.split_once(" where ").unwrap_or((rest, ""));
    let limits = limits.split(" and ").filter(|limit| !limit.is_empty()).map(limit_of_text).collect();

    (prefix, HeldEntry { rule: rule.to_owned(), limits, hash: None })
}

impl ScopeModel {
    /// The state of a scope account, which the registry checked when it wrote it.
    pub(super) fn read(data: &[u8]) -> Result<Self, intents_spec::SpecError> {
        let scope = Scope::parse(data)?;
        let held = |(position, entry): (usize, &ScopeEntry)| -> Result<HeldEntry, intents_spec::SpecError> {
            let limits = entry.limits()?.iter().map(|limit| HeldLimit {
                input: limit.input,
                op: limit.op().ok(),
                zero: limit.value == [0; 32],
                book_kind: match limit.op() {
                    Ok(ScopeOp::InLabelBook) => limit.value,
                    _ => [0; 32],
                },
                fixed: fixed_address(limit),
            });
            let start = position.checked_mul(SCOPE_ENTRY_LEN).and_then(|offset| offset.checked_add(SCOPE_HEADER_LEN));
            let stored = start.and_then(|start| data.get(start..start.checked_add(SCOPE_ENTRY_LEN)?));

            Ok(HeldEntry { rule: entry.rule()?.to_owned(), limits: limits.collect(), hash: stored.map(sha256) })
        };
        let (allows, restrictions): (Vec<_>, Vec<_>) =
            scope.entries.iter().enumerate().partition(|(_, entry)| entry.allows());

        Ok(Self {
            lock: scope.header.lock()?,
            authority: scope.header.authority,
            follows: scope.header.follows(),
            loosen_delay_hours: scope.header.loosen_delay_hours.get(),
            allows: allows.into_iter().map(held).collect::<Result<_, _>>()?,
            restrictions: restrictions.into_iter().map(held).collect::<Result<_, _>>()?,
        })
    }

    fn applies_now(&self, effect: Effect) -> bool {
        match effect {
            Effect::Tightens => self.lock != ScopeLock::Frozen,
            Effect::Loosens => self.lock == ScopeLock::Editable && self.loosen_delay_hours == 0,
            Effect::HandsOver => self.loosen_delay_hours == 0,
        }
    }

    /// The state that `intents` leave. Only the intents that name `scope` change it.
    pub(super) fn apply(&self, intents: &[IntentRequest], scope: &Address) -> Result<Self, UnknownChange> {
        let mut own = intents.iter().filter(|intent| input_address(&intent.inputs, "scope").as_ref() == Some(scope));

        own.try_fold(self.clone(), |state, intent| {
            let (effect, next) = state.step(intent)?;

            Ok(match state.applies_now(effect) {
                true => next,
                false => state,
            })
        })
    }

    /// The effect of one intent and the state that it would leave.
    fn step(&self, intent: &IntentRequest) -> Result<(Effect, Self), UnknownChange> {
        let inputs = &intent.inputs;
        let name = solana_org_name(&intent.interface).unwrap_or(&intent.interface);
        let story = |entry: String| self.widened(&[entry]);
        let text = |input: &str| inputs.get(input).and_then(Value::as_str).unwrap_or_default().to_owned();

        Ok(match name {
            "scope.widen" => self.widened(&texts(inputs, "entries")),
            "scope.narrow" => self.narrowed(&texts(inputs, "remove"), &texts(inputs, "replace")),
            "scope.setLock" => (Effect::Tightens, self.locked(inputs.get("lock").and_then(Value::as_str))),
            "scope.setAuthority" => {
                let authority = input_address(inputs, "newAuthority").unwrap_or(self.authority);

                (Effect::HandsOver, Self { authority, ..self.clone() })
            }
            "scope.follow" => (Effect::Loosens, Self { follows: input_address(inputs, "follows"), ..self.clone() }),
            "scope.setLoosenDelay" => {
                let hours = number(inputs.get("hours")).unwrap_or(self.loosen_delay_hours);
                let effect = if hours < self.loosen_delay_hours { Effect::Loosens } else { Effect::Tightens };

                (effect, Self { loosen_delay_hours: hours, ..self.clone() })
            }
            "scope.removeGuard" => (Effect::Loosens, self.clone()),
            "scope.addGuard" | "scope.setMaxMessageAge" | "scope.setMinimumVersionAge" | "scope.cancelChange" => {
                (Effect::Tightens, self.clone())
            }
            "scope.story.allowPublisher" => story(format!("org:{}", text("organization"))),
            "scope.story.allowAction" => story(format!("interface:{}", text("action"))),
            "scope.story.allowProvider" => story(format!("impl:{}", text("provider"))),
            "scope.story.blockAction" => story(format!("deny:interface:{}", text("action"))),
            "scope.story.blockProvider" => story(format!("deny:impl:{}", text("provider"))),
            "scope.story.sendToLabeled" => self.widened(&items(inputs, |[action, recipient, _]| {
                format!("limit:interface:{action} where {recipient} in label book as wallet")
            })),
            "scope.story.limitSend" => {
                let amount = inputs.get("amount").map(Value::to_string).unwrap_or_default();
                let (amount, mint) = (amount.trim_matches('"'), text("mint"));

                self.widened(&items(inputs, |[action, input, mint_input]| {
                    format!("limit:interface:{action} where {input} <= {amount} and {mint_input} == {mint}")
                }))
            }
            "scope.story.onlyPublisher" => self.allowed_only(&prefixed("org:", &texts(inputs, "organizations"))),
            "scope.story.onlyActions" => self.allowed_only(&prefixed("interface:", &texts(inputs, "actions"))),
            "scope.story.freeze" => (Effect::Tightens, self.locked(Some("frozen"))),
            "scope.story.allowLessOnly" => (Effect::Tightens, self.locked(Some("narrowOnly"))),
            "scope.story.stopFollowing" => (Effect::Loosens, Self { follows: None, ..self.clone() }),
            name if GUARD_ACTIONS.contains(&name) => (Effect::Tightens, self.clone()),
            _ => return Err(UnknownChange(intent.interface.clone())),
        })
    }

    fn widened(&self, entries: &[String]) -> (Effect, Self) {
        let (allows, restrictions): (Vec<_>, Vec<_>) =
            entries.iter().map(|entry| entry_of_text(entry)).partition(|(prefix, _)| *prefix == EntryPrefix::Allow);
        let effect = if entries.is_empty() || !allows.is_empty() { Effect::Loosens } else { Effect::Tightens };
        let joined = |held: &[HeldEntry], added: Vec<(EntryPrefix, HeldEntry)>| {
            held.iter().cloned().chain(added.into_iter().map(|(_, entry)| entry)).collect()
        };

        (
            effect,
            Self {
                allows: joined(&self.allows, allows),
                restrictions: joined(&self.restrictions, restrictions),
                ..self.clone()
            },
        )
    }

    fn narrowed(&self, remove: &[String], replace: &[String]) -> (Effect, Self) {
        let removals: Vec<Removal<'_>> = remove.iter().map(|text| Removal::of(text)).collect();
        let replacements: Vec<HeldEntry> = replace.iter().map(|text| entry_of_text(text).1).collect();
        let replaced: Vec<String> = replacements.iter().map(|replacement| replacement.rule.clone()).collect();
        let dropped = |entry: &HeldEntry| {
            removals.iter().any(|removal| matches!(removal, Removal::Allow(rule) if *rule == entry.rule))
                || replaced.contains(&entry.rule)
        };
        let restrictions: Vec<HeldEntry> = self
            .restrictions
            .iter()
            .filter(|held| !removals.iter().any(|removal| removal.names_restriction(held)))
            .cloned()
            .collect();
        let effect = if restrictions.len() < self.restrictions.len() { Effect::Loosens } else { Effect::Tightens };
        let allows = self.allows.iter().filter(|entry| !dropped(entry)).cloned().chain(replacements).collect();

        (effect, Self { allows, restrictions, ..self.clone() })
    }

    /// The allow rules become `kept`, as `AllowOnlyScopeEntries` builds them: the rules that the scope
    /// lacks are added, and every other allow rule goes. Restrictions stay.
    fn allowed_only(&self, kept: &[String]) -> (Effect, Self) {
        let added: Vec<HeldEntry> = kept
            .iter()
            .filter(|rule| !self.allows.iter().any(|held| &held.rule == *rule))
            .map(|rule| entry_of_text(rule).1)
            .collect();
        let effect = if added.is_empty() { Effect::Tightens } else { Effect::Loosens };
        let allows = self.allows.iter().filter(|held| kept.contains(&held.rule)).cloned().chain(added).collect();

        (effect, Self { allows, ..self.clone() })
    }

    fn locked(&self, lock: Option<&str>) -> Self {
        let lock = match lock {
            Some("narrowOnly") => ScopeLock::NarrowOnly,
            Some("frozen") => ScopeLock::Frozen,
            Some(_) | None => self.lock,
        };

        Self { lock: if lock.code() > self.lock.code() { lock } else { self.lock }, ..self.clone() }
    }
}

/// The entry of each item of `actions`, from its words: the action and the inputs that its limit
/// names, as `AddScopeEntries` builds them. A missing word is empty, which no input is named.
fn items(inputs: &Map<String, Value>, entry: impl Fn([&str; 3]) -> String) -> Vec<String> {
    texts(inputs, "actions")
        .iter()
        .map(|item| {
            let mut words = item.split(' ');
            let mut next = || words.next().unwrap_or_default();
            entry([next(), next(), next()])
        })
        .collect()
}

fn prefixed(prefix: &str, values: &[String]) -> Vec<String> {
    values.iter().map(|value| format!("{prefix}{value}")).collect()
}

/// The guard actions. Each one tightens: a rule that it sets also adds the scope guard to a scope that
/// does not name it, and the others change only the guard's config or counter. The model holds no
/// guard, because a guard limits how much leaves, not which action can pay out.
const GUARD_ACTIONS: [&str; 10] = [
    "guard.limitOutflow",
    "guard.removeOutflowLimit",
    "guard.blockUnlistedTokens",
    "guard.allowUnlistedTokens",
    "guard.delayAction",
    "guard.removeDelay",
    "guard.register",
    "guard.schedule",
    "guard.cancelSchedule",
    "guard.cancelByVersion",
];

/// A removed text of a narrowing, as the registry's builder reads it
/// (`programs/core/registry/src/builder/update_scope.rs`).
#[derive(Debug, PartialEq, Eq)]
enum Removal<'t> {
    Allow(&'t str),
    Deny(&'t str),
    Limit(HeldEntry),
    LimitEntry(&'t str),
}

impl<'t> Removal<'t> {
    fn of(text: &'t str) -> Self {
        match EntryPrefix::split(text.trim()) {
            (EntryPrefix::Allow, rule) => Self::Allow(rule),
            (EntryPrefix::Deny, rule) => Self::Deny(rule),
            (EntryPrefix::Limit, rest) => match rest.split_once(" entry ") {
                Some((rule, hash)) if !rule.contains(" where ") => Self::LimitEntry(hash),
                Some(_) | None => Self::Limit(entry_of_text(text).1),
            },
        }
    }

    fn names_restriction(&self, held: &HeldEntry) -> bool {
        match self {
            Self::Allow(_) => false,
            Self::Deny(rule) => held.rule == *rule && held.limits.is_empty(),
            Self::Limit(entry) => held.rule == entry.rule && same_limits(&held.limits, &entry.limits),
            Self::LimitEntry(hash) => {
                held.hash.is_some_and(|stored| intents_client::json::base58(&Address(stored)) == *hash)
            }
        }
    }
}

/// The same inputs, operators and label kinds. A text states any other value in the units that
/// people read, so that value is not compared.
fn same_limits(held: &[HeldLimit], stated: &[HeldLimit]) -> bool {
    let same = |one: &HeldLimit, limit: &HeldLimit| {
        one.input == limit.input && one.op == limit.op && one.book_kind == limit.book_kind
    };

    held.len() == stated.len() && stated.iter().all(|limit| held.iter().any(|one| same(one, limit)))
}

/// The name of a `solana.org` interface without its version, such as `scope.widen`.
pub(super) fn solana_org_name(interface: &str) -> Option<&str> {
    let name = interface.strip_prefix("solana.org/")?;

    Some(name.split_once('@').map_or(name, |(name, _)| name))
}

pub(super) fn input_address(inputs: &Map<String, Value>, name: &str) -> Option<Address> {
    inputs.get(name).and_then(Value::as_str).and_then(from_base58)
}

pub(super) fn texts(inputs: &Map<String, Value>, name: &str) -> Vec<String> {
    let list = inputs.get(name).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();

    list.iter().filter_map(Value::as_str).map(str::to_owned).collect()
}

fn number(value: Option<&Value>) -> Option<u16> {
    match value? {
        Value::Number(number) => number.as_u64().and_then(|number| u16::try_from(number).ok()),
        Value::String(text) => text.parse().ok(),
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
    }
}
