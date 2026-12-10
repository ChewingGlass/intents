//! Post conditions, which interfaces and implementations write the same way:
//! `{ "outflow": { "from": "{inputs.from}", "mint": "{inputs.mint}", "max": "{inputs.amount}" } }`.
//! The renderer words each guarantee from its check, so a postcondition states no `message`. A
//! `mint` can be an address, such as SOL's, in place of a reference.

use sdp_intents_spec::wire::{PoolRefV1, PostConditionV1, RangeV1, ValueRefV1};
use sdp_intents_spec::{Address, BaseType, CheckKind, ValueSource};

use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::address;
use crate::reader::{list, Node, Object, Sink};
use crate::reference::{parse_value, ValueText};
use crate::scope::Names;
use crate::template::compile_template;
use crate::writer::{AddressTable, Pool};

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
pub(crate) const CHECKS: [Check; 10] = [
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
    Check { key: "noAuthorityChange", kind: CheckKind::NoAuthorityChange, args: &[arg("account", Want::Address, 0)] },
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
        key: "noOutflow",
        kind: CheckKind::NoOutflow,
        args: &[arg("from", Want::Address, 0), arg("mint", Want::Mint, 1)],
    },
    Check {
        key: "closes",
        kind: CheckKind::Closes,
        args: &[arg("from", Want::Address, 0), arg("mint", Want::Mint, 1)],
    },
    Check {
        key: "setsAuthority",
        kind: CheckKind::SetsAuthority,
        args: &[arg("account", Want::Address, 0), arg("to", Want::Address, 1)],
    },
];

/// Where post conditions write their text and their program addresses.
pub struct Output<'w> {
    pub pool: &'w mut Pool,
    pub addresses: &'w mut AddressTable,
}

/// What the document allows of a postcondition.
#[derive(Clone, Copy)]
pub struct Allows {
    /// False for an interface, because an interface names no programs and no account kinds. It
    /// allows `invokesOnly` and `setsAuthority`.
    pub invokes_only: bool,
    /// Always false: a postcondition states no message.
    pub message: bool,
}

pub fn read_post_condition(
    node: &Node<'_>,
    names: &Names<'_>,
    allows: Allows,
    output: Output<'_>,
    sink: &mut Sink,
) -> Option<PostConditionV1> {
    let mut object = node.object(sink)?;
    let message_node = object.field("message");

    if let (Some(node), false) = (&message_node, allows.message) {
        sink.push(
            Diagnostic::new(Code::InvalidValue, &node.pointer, "a postcondition states no message")
                .at_key()
                .help("delete `message`. The renderer words each guarantee from its check."),
        );
    }

    let message = message_node.map(|message| compile_template(&message, names, sink));
    let check = find_check(&object, sink)?;
    let body = object.required(check.key, sink)?;
    object.finish(sink);

    if matches!(check.kind, CheckKind::InvokesOnly | CheckKind::SetsAuthority) && !allows.invokes_only {
        let reason = match check.kind == CheckKind::SetsAuthority {
            true => "an interface declares no account kinds",
            false => "an interface names no programs",
        };

        sink.push(
            Diagnostic::new(Code::InvalidValue, &body.pointer, format!("an interface cannot state `{}`", check.key))
                .at_key()
                .help(format!("{reason}. State `{}` in the implementation.", check.key)),
        );

        return None;
    }

    let message = match message {
        Some(message) => output.pool.add(&message?),
        None => PoolRefV1::default(),
    };
    let mut condition = PostConditionV1 { check: check.kind.into(), message, ..PostConditionV1::default() };

    if check.kind == CheckKind::InvokesOnly {
        condition.programs = read_programs(&body, output.addresses, sink)?;
    } else {
        let args = read_args(&body, check, ArgScope { names, addresses: output.addresses }, sink)?;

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
    let found = object.only_key_except("message").and_then(|key| CHECKS.iter().find(|check| check.key == key));

    if found.is_none() {
        sink.push(
            Diagnostic::new(Code::MissingKey, object.pointer(), "a post condition names one check")
                .help(format!("the checks are {}", list(&keys))),
        );
    }

    found
}

/// What an argument resolves against: the document's names, and its addresses for a literal mint.
struct ArgScope<'s, 'n> {
    names: &'s Names<'n>,
    addresses: &'s mut AddressTable,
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
        (Ok(ValueText::Literal(_)), Want::Address | Want::Amount) => {
            sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, "a post condition argument must be a reference")
                    .help("name an input or an output, such as `{inputs.amount}`. Only a `mint` can be an address"),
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
