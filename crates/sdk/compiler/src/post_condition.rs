//! Post conditions, which interfaces and implementations write the same way:
//! `{ "outflow": { "from": "{inputs.from}", "mint": "{inputs.mint}", "max": "{inputs.amount}" } }`.
//! The renderer words each guarantee from its check. A `mint` can be an address, such as SOL's, in
//! place of a reference, and an amount can be a decimal, such as `"max": "0"`.

use intents_spec::layout::ImplementationAddresses;
use intents_spec::wire::{LiteralV1, PostConditionV1};
use intents_spec::{Address, BaseType, CheckKind, Index, Range, Stater, ValueRef, ValueType};

use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::address;
use crate::reader::{list, Node, Object, Sink};
use crate::reference::{parse_value, ValueText};
use crate::scope::Names;
use crate::writer::{AddressTable, Pool};

/// A check as the spec decodes it. `Check` in this module is the JSON form of a check.
type SpecCheck = intents_spec::Check<ValueRef, ValueRef>;

const U128: ValueType = ValueType { base: BaseType::U128, array: false };

/// The kind of value that an argument must name.
#[derive(Clone, Copy)]
enum Want {
    Address,
    Mint,
    Amount,
}

pub(crate) struct CheckArg {
    pub(crate) key: &'static str,
    want: Want,
}

const fn arg(key: &'static str, want: Want) -> CheckArg {
    CheckArg { key, want }
}

pub(crate) struct Check {
    pub(crate) key: &'static str,
    pub(crate) kind: CheckKind,
    pub(crate) args: &'static [CheckArg],
}

/// The keys of each check, in the order that the definitions write them and that [`check_values`]
/// lists the values. The decompiler writes the same keys.
pub(crate) const CHECKS: [Check; 7] = [
    Check {
        key: "outflow",
        kind: CheckKind::Outflow,
        args: &[arg("from", Want::Address), arg("mint", Want::Mint), arg("max", Want::Amount)],
    },
    Check {
        key: "inflow",
        kind: CheckKind::Inflow,
        args: &[arg("to", Want::Address), arg("mint", Want::Mint), arg("min", Want::Amount)],
    },
    Check { key: "noOtherOutflows", kind: CheckKind::NoOtherOutflows, args: &[arg("from", Want::Address)] },
    Check { key: "invokesOnly", kind: CheckKind::InvokesOnly, args: &[] },
    Check {
        key: "delegates",
        kind: CheckKind::Delegates,
        args: &[
            arg("from", Want::Address),
            arg("mint", Want::Mint),
            arg("to", Want::Address),
            arg("max", Want::Amount),
        ],
    },
    Check {
        key: "noDelegate",
        kind: CheckKind::NoDelegate,
        args: &[arg("from", Want::Address), arg("mint", Want::Mint)],
    },
    Check { key: "closes", kind: CheckKind::Closes, args: &[arg("from", Want::Address), arg("mint", Want::Mint)] },
];

/// The values of `check`, in the order of its keys in [`CHECKS`].
pub(crate) fn check_values(check: &SpecCheck) -> Vec<ValueRef> {
    match *check {
        SpecCheck::Outflow { from, mint, max } => vec![from, mint, max],
        SpecCheck::Inflow { to, mint, min } => vec![to, mint, min],
        SpecCheck::NoOtherOutflows { from } => vec![from],
        SpecCheck::InvokesOnly { .. } => Vec::new(),
        SpecCheck::Delegates { from, mint, to, max } => vec![from, mint, to, max],
        SpecCheck::NoDelegate { from, mint } | SpecCheck::Closes { from, mint } => vec![from, mint],
    }
}

/// The check of `kind` with `values` in the order of its keys in [`CHECKS`], or `None` when the
/// count of values is not the count of keys.
fn check_of(kind: CheckKind, values: &[ValueRef]) -> Option<SpecCheck> {
    match (kind, values) {
        (CheckKind::Outflow, [from, mint, max]) => Some(SpecCheck::Outflow { from: *from, mint: *mint, max: *max }),
        (CheckKind::Inflow, [to, mint, min]) => Some(SpecCheck::Inflow { to: *to, mint: *mint, min: *min }),
        (CheckKind::NoOtherOutflows, [from]) => Some(SpecCheck::NoOtherOutflows { from: *from }),
        (CheckKind::Delegates, [from, mint, to, max]) => {
            Some(SpecCheck::Delegates { from: *from, mint: *mint, to: *to, max: *max })
        }
        (CheckKind::NoDelegate, [from, mint]) => Some(SpecCheck::NoDelegate { from: *from, mint: *mint }),
        (CheckKind::Closes, [from, mint]) => Some(SpecCheck::Closes { from: *from, mint: *mint }),
        _ => None,
    }
}

/// Where a literal amount goes: the document's literals table and its pool. An amount is a `u128`
/// literal, as an expression's integer is.
pub struct Literals<'t> {
    pub literals: &'t mut Vec<LiteralV1>,
    pub pool: &'t mut Pool,
}

pub fn read_post_condition(
    node: &Node<'_>,
    names: &Names<'_>,
    stater: Stater,
    addresses: &mut AddressTable,
    literals: Literals<'_>,
    sink: &mut Sink,
) -> Option<PostConditionV1> {
    let mut object = node.object(sink)?;
    let check = find_check(&object, sink)?;
    let body = object.required(check.key, sink)?;
    object.finish(sink);

    if !check.kind.stated_by(stater) {
        sink.push(
            Diagnostic::new(Code::InvalidValue, &body.pointer, format!("an interface cannot state `{}`", check.key))
                .at_key()
                .help(format!("an interface names no programs. State `{}` in the implementation.", check.key)),
        );

        return None;
    }

    let spec_check = match check.kind {
        CheckKind::InvokesOnly => SpecCheck::InvokesOnly { programs: read_programs(&body, addresses, sink)? },
        kind @ (CheckKind::Outflow
        | CheckKind::Inflow
        | CheckKind::NoOtherOutflows
        | CheckKind::Delegates
        | CheckKind::NoDelegate
        | CheckKind::Closes) => {
            check_of(kind, &read_args(&body, check, ArgScope { names, stater, addresses, literals }, sink)?)?
        }
    };

    Some(PostConditionV1::new(spec_check))
}

fn find_check(object: &Object<'_>, sink: &mut Sink) -> Option<&'static Check> {
    let keys: Vec<&str> = CHECKS.iter().map(|check| check.key).collect();
    let found = object.only_key_except("").and_then(|key| CHECKS.iter().find(|check| check.key == key));

    if found.is_none() {
        sink.push(
            Diagnostic::new(Code::MissingKey, object.pointer(), "a post condition names one check")
                .help(format!("the checks are {}", list(&keys))),
        );
    }

    found
}

/// What an argument resolves against: the document's names, its addresses for a literal mint, and
/// its literals for a literal amount.
struct ArgScope<'s, 'n> {
    names: &'s Names<'n>,
    stater: Stater,
    addresses: &'s mut AddressTable,
    literals: Literals<'s>,
}

fn read_args(body: &Node<'_>, check: &Check, mut scope: ArgScope<'_, '_>, sink: &mut Sink) -> Option<Vec<ValueRef>> {
    let mut object = body.object(sink)?;
    let resolved: Vec<Option<ValueRef>> = check
        .args
        .iter()
        .map(|arg| object.required(arg.key, sink).and_then(|node| read_arg(&node, arg.want, &mut scope, sink)))
        .collect();
    object.finish(sink);

    resolved.into_iter().collect()
}

fn read_arg(node: &Node<'_>, want: Want, scope: &mut ArgScope<'_, '_>, sink: &mut Sink) -> Option<ValueRef> {
    let text = node.str(sink)?;

    let reference = match (parse_value(text), want) {
        (Ok(ValueText::Reference(reference)), _) => reference,
        (Ok(ValueText::Literal(literal)), Want::Mint) => return literal_mint(node, &literal, scope, sink),
        (Ok(ValueText::Literal(literal)), Want::Amount) => {
            return literal_amount(node, &literal, scope, sink);
        }
        (Ok(ValueText::Literal(_)), Want::Address) => {
            sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, "a post condition address must be a reference")
                    .help("name an input or an output, such as `{inputs.from}`. Only a `mint` can be an address"),
            );

            return None;
        }
        (Err(reason), _) => {
            sink.push(Diagnostic::new(Code::BadTemplate, &node.pointer, reason));

            return None;
        }
    };

    let resolved = scope.names.resolve(reference, &node.pointer, sink)?;
    let base = resolved.shape.value_type.base;

    let fits = !resolved.shape.value_type.array
        && match want {
            Want::Address => matches!(base, BaseType::Address | BaseType::Mint),
            Want::Mint => base == BaseType::Mint,
            Want::Amount => base.is_unsigned(),
        };

    if !fits {
        let expected = match want {
            Want::Address => "an address",
            Want::Mint => "a mint",
            Want::Amount => "an unsigned amount",
        };

        sink.push(Diagnostic::new(
            Code::InvalidValue,
            &node.pointer,
            format!("`{text}` is a `{}`, and this argument needs {expected}", crate::value_type::name(base)),
        ));

        return None;
    }

    Some(resolved.value)
}

/// A mint that the check names by its address, such as SOL's `11111111111111111111111111111111`.
fn literal_mint(node: &Node<'_>, text: &str, scope: &mut ArgScope<'_, '_>, sink: &mut Sink) -> Option<ValueRef> {
    let mint = address(text).map_err(|reason| sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, reason)));

    Some(address_value(scope.stater, scope.addresses.index(Address::from(mint.ok()?))))
}

/// Entry `index` of the addresses table of the document that `stater` names.
pub(crate) fn address_value(stater: Stater, index: u8) -> ValueRef {
    match stater {
        Stater::Interface => ValueRef::Address(Index::new(index)),
        Stater::Implementation => ValueRef::ImplementationAddress(Index::new(index)),
    }
}

/// Entry `index` of the literals table of the document that `stater` names.
pub(crate) fn literal_value(stater: Stater, index: u8) -> ValueRef {
    match stater {
        Stater::Interface => ValueRef::Literal(Index::new(index)),
        Stater::Implementation => ValueRef::ImplementationLiteral(Index::new(index)),
    }
}

/// An amount that the check states as a decimal, such as the `"0"` of an outflow that sends nothing.
fn literal_amount(node: &Node<'_>, text: &str, scope: &mut ArgScope<'_, '_>, sink: &mut Sink) -> Option<ValueRef> {
    let literals = &mut scope.literals;
    let Ok(amount) = text.parse::<u128>() else {
        sink.push(
            Diagnostic::new(Code::InvalidValue, &node.pointer, format!("`{text}` is not an unsigned amount"))
                .help("write a decimal integer, such as `\"0\"`, or name an input, such as `{inputs.amount}`"),
        );

        return None;
    };

    let index = crate::limits::fit_u8(literals.literals.len(), &node.pointer, "literals", sink)?;
    literals.literals.push(LiteralV1 { value_type: U128.into(), bytes: literals.pool.add(&amount.to_le_bytes()) });

    Some(literal_value(scope.stater, index))
}

fn read_programs(
    body: &Node<'_>,
    addresses: &mut AddressTable,
    sink: &mut Sink,
) -> Option<Range<ImplementationAddresses>> {
    let programs = body.array(sink)?;
    let parsed: Vec<Option<Address>> = programs
        .iter()
        .map(|program| {
            let text = program.str(sink)?;

            address(text)
                .map(Address::from)
                .map_err(|reason| sink.push(Diagnostic::new(Code::InvalidValue, &program.pointer, reason)))
                .ok()
        })
        .collect();
    let programs: Vec<Address> = parsed.into_iter().collect::<Option<_>>()?;

    Some(addresses.push_run(&programs))
}
