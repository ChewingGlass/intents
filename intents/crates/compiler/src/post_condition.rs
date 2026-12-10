//! Post conditions, which interfaces and implementations write the same way:
//! `{ "outflow": { "from": "{inputs.from}", "mint": "{inputs.mint}", "max": "{inputs.amount}" } }`.
//! The renderer words each guarantee from its check. A `mint` can be an address, such as SOL's, in
//! place of a reference, and an amount can be a decimal, such as `"max": "0"`.

use sdp_intents_spec::wire::{LiteralV1, PostConditionV1, RangeV1, ValueRefV1};
use sdp_intents_spec::{Address, BaseType, CheckKind, ValueSource, ValueType};

use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::address;
use crate::reader::{list, Node, Object, Sink};
use crate::reference::{parse_value, ValueText};
use crate::scope::Names;
use crate::writer::{AddressTable, Pool};

const U128: ValueType = ValueType { base: BaseType::U128, array: false };

/// The kind of value that an argument must name.
#[derive(Clone, Copy)]
enum Want {
    Address,
    Mint,
    Amount,
}

/// Where a check stores an argument: one of `args`, or the delegate that `delegates` keeps in
/// `programs` (`PostConditionV1::delegate`).
#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Arg(usize),
    Delegate,
}

pub(crate) struct CheckArg {
    pub(crate) key: &'static str,
    want: Want,
    pub(crate) slot: Slot,
}

const fn arg(key: &'static str, want: Want, index: usize) -> CheckArg {
    CheckArg { key, want, slot: Slot::Arg(index) }
}

pub(crate) struct Check {
    pub(crate) key: &'static str,
    pub(crate) kind: CheckKind,
    pub(crate) args: &'static [CheckArg],
}

/// The keys of each check, in the order that the definitions write them. The decompiler writes the
/// same keys.
pub(crate) const CHECKS: [Check; 7] = [
    Check {
        key: "outflow",
        kind: CheckKind::Outflow,
        args: &[arg("from", Want::Address, 0), arg("mint", Want::Mint, 1), arg("max", Want::Amount, 2)],
    },
    Check {
        key: "inflow",
        kind: CheckKind::Inflow,
        args: &[arg("to", Want::Address, 0), arg("mint", Want::Mint, 1), arg("min", Want::Amount, 2)],
    },
    Check { key: "noOtherOutflows", kind: CheckKind::NoOtherOutflows, args: &[arg("from", Want::Address, 0)] },
    Check { key: "invokesOnly", kind: CheckKind::InvokesOnly, args: &[] },
    Check {
        key: "delegates",
        kind: CheckKind::Delegates,
        args: &[
            arg("from", Want::Address, 0),
            arg("mint", Want::Mint, 1),
            CheckArg { key: "to", want: Want::Address, slot: Slot::Delegate },
            arg("max", Want::Amount, 2),
        ],
    },
    Check {
        key: "noDelegate",
        kind: CheckKind::NoDelegate,
        args: &[arg("from", Want::Address, 0), arg("mint", Want::Mint, 1)],
    },
    Check {
        key: "closes",
        kind: CheckKind::Closes,
        args: &[arg("from", Want::Address, 0), arg("mint", Want::Mint, 1)],
    },
];

/// What the document allows of a postcondition.
#[derive(Clone, Copy)]
pub struct Allows {
    /// False for an interface, because an interface names no programs. It allows `invokesOnly`.
    pub invokes_only: bool,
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
    allows: Allows,
    addresses: &mut AddressTable,
    literals: Literals<'_>,
    sink: &mut Sink,
) -> Option<PostConditionV1> {
    let mut object = node.object(sink)?;
    let check = find_check(&object, sink)?;
    let body = object.required(check.key, sink)?;
    object.finish(sink);

    if check.kind == CheckKind::InvokesOnly && !allows.invokes_only {
        sink.push(
            Diagnostic::new(Code::InvalidValue, &body.pointer, format!("an interface cannot state `{}`", check.key))
                .at_key()
                .help(format!("an interface names no programs. State `{}` in the implementation.", check.key)),
        );

        return None;
    }

    let mut condition = PostConditionV1 { check: check.kind.into(), ..PostConditionV1::default() };

    if check.kind == CheckKind::InvokesOnly {
        condition.programs = read_programs(&body, addresses, sink)?;
    } else {
        let args = read_args(&body, check, ArgScope { names, addresses, literals }, sink)?;

        check.args.iter().zip(args).for_each(|(arg, value)| match arg.slot {
            Slot::Arg(index) => {
                if let Some(held) = condition.args.get_mut(index) {
                    *held = value;
                }
            }
            Slot::Delegate => condition.programs = RangeV1 { first: value.source, count: value.index },
        });
    }

    Some(condition)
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
    addresses: &'s mut AddressTable,
    literals: Literals<'s>,
}

fn read_args(body: &Node<'_>, check: &Check, mut scope: ArgScope<'_, '_>, sink: &mut Sink) -> Option<Vec<ValueRefV1>> {
    let mut object = body.object(sink)?;
    let resolved: Vec<Option<ValueRefV1>> = check
        .args
        .iter()
        .map(|arg| object.required(arg.key, sink).and_then(|node| read_arg(&node, arg.want, &mut scope, sink)))
        .collect();
    object.finish(sink);

    resolved.into_iter().collect()
}

fn read_arg(node: &Node<'_>, want: Want, scope: &mut ArgScope<'_, '_>, sink: &mut Sink) -> Option<ValueRefV1> {
    let text = node.str(sink)?;

    let reference = match (parse_value(text), want) {
        (Ok(ValueText::Reference(reference)), _) => reference,
        (Ok(ValueText::Literal(literal)), Want::Mint) => return literal_mint(node, &literal, scope.addresses, sink),
        (Ok(ValueText::Literal(literal)), Want::Amount) => {
            return literal_amount(node, &literal, &mut scope.literals, sink);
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
fn literal_mint(node: &Node<'_>, text: &str, addresses: &mut AddressTable, sink: &mut Sink) -> Option<ValueRefV1> {
    let mint = address(text).map_err(|reason| sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, reason)));

    Some(ValueRefV1 { source: ValueSource::Address.into(), index: addresses.index(Address::from(mint.ok()?)) })
}

/// An amount that the check states as a decimal, such as the `"0"` of an outflow that sends nothing.
fn literal_amount(node: &Node<'_>, text: &str, literals: &mut Literals<'_>, sink: &mut Sink) -> Option<ValueRefV1> {
    let Ok(amount) = text.parse::<u128>() else {
        sink.push(
            Diagnostic::new(Code::InvalidValue, &node.pointer, format!("`{text}` is not an unsigned amount"))
                .help("write a decimal integer, such as `\"0\"`, or name an input, such as `{inputs.amount}`"),
        );

        return None;
    };

    let index = crate::limits::fit_u8(literals.literals.len(), &node.pointer, "literals", sink)?;
    literals.literals.push(LiteralV1 { value_type: U128.into(), bytes: literals.pool.add(&amount.to_le_bytes()) });

    Some(ValueRefV1 { source: ValueSource::Literal.into(), index })
}

fn read_programs(body: &Node<'_>, addresses: &mut AddressTable, sink: &mut Sink) -> Option<RangeV1> {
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
