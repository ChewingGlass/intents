//! The entries of a scope change as the signer reads them: `<rule>`, or
//! `<rule> where <input> <op> <value> and <input> <op> <value>`. The builder reads the interface
//! version of each rule with limits, and the mint of each amount limit. It prints every entry again
//! from the parsed values and refuses an entry that prints otherwise. So the message prints each
//! entry as the registry stores it, and an amount shows in its mint's decimals.
//!
//! A limit value is an integer, a decimal amount, `true` or `false`, a Base58 address, a string,
//! or the hex of bytes. A string cannot hold `;`, ` and ` or a control character, so the printed
//! entries split one way. An array input has no limit here. The registry instruction checks every
//! entry again.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use intents_spec::{AmountUnit, BaseType, Implementation, Interface, ValueRef, ValueType};

use anchor_lang::prelude::*;
use intents_builder::Build;
use intents_render::{base58, decimal_digits, with_decimals};
use intents_spec::registry::scope::{ScopeOp, MAX_LIMITS};
use intents_spec::values::mint::{mint_decimals, MintAccount, NATIVE_MINT};
use intents_spec::wire::DocumentKind;
use intents_spec::InputV1;
use intents_vector_text::ScopeRule;
use pinocchio::account::{AccountView, Ref};

use crate::builder::accounts::{index_address, organization_address, version_address, IndexAccount};
use crate::builder::refusal::{Refusal, Stop};
use crate::state::semver;
use crate::state::version;
use crate::state::wire::SemverV1;
use crate::{ScopeEntryArgs, ScopeLimitArgs};

/// What a build adds to a scope instruction. Each entry's `interface` and `implementation` index
/// `version_accounts`, which follow the instruction's own accounts.
pub struct CompiledEntries {
    pub args: Vec<ScopeEntryArgs>,
    pub version_accounts: Vec<Address>,
}

struct EntryText<'t> {
    rule: ScopeRule<'t>,
    limits: Vec<LimitText<'t>>,
}

struct LimitText<'t> {
    input: &'t str,
    op: ScopeOp,
    value: &'t str,
}

/// The interface that a limited entry's limits name, and the implementation version of an
/// `impl:` rule.
struct LimitedEntry<'a> {
    entry: usize,
    interface_index: &'a AccountView,
    lowest: SemverV1,
    implementation: Option<Address>,
}

/// A limit's input in its interface, and where the decimals of an amount come from.
struct TypedLimit<'i> {
    kind: ValueType,
    unit: LimitUnit<'i>,
}

/// An amount's mint is fixed by the interface, or it is the value of a sibling `==` limit on the
/// named input. That input holds a mint or a decimal count.
#[derive(Clone, Copy)]
enum LimitUnit<'i> {
    Plain,
    FixedMint(Address),
    MintInput(&'i [u8]),
    DecimalsInput(&'i [u8]),
}

pub fn compile(build: &mut Build<'_>, texts: &[String]) -> core::result::Result<CompiledEntries, Stop> {
    let entries: Vec<EntryText<'_>> =
        texts.iter().map(|text| parse_entry(text)).collect::<core::result::Result<_, _>>()?;
    let limited = locate(build, &entries)?;

    let versions: Vec<Address> =
        limited.iter().map(|limited| interface_version(build, limited)).collect::<core::result::Result<_, Stop>>()?;
    let version_views = build.require_accounts(&versions)?;

    let documents: Vec<Ref<'_, [u8]>> = version_views
        .iter()
        .map(|view| version::load(view, DocumentKind::Interface).map_err(|_| Refusal::NoInterfaceVersion))
        .collect::<core::result::Result<_, _>>()?;
    let interfaces: Vec<Interface<'_>> = documents
        .iter()
        .map(|data| {
            let document = version::document(data).map_err(|_| Refusal::NoInterfaceVersion)?;

            Interface::parse_published(document).map_err(|_| Refusal::NoInterfaceVersion)
        })
        .collect::<core::result::Result<_, _>>()?;
    let typed: Vec<Vec<TypedLimit<'_>>> = limited
        .iter()
        .zip(&interfaces)
        .map(|(limited, interface)| type_limits(interface, entries.get(limited.entry)))
        .collect::<core::result::Result<_, _>>()?;

    let mints = amount_mints(&entries, &limited, &typed)?;
    let mint_views = build.require_accounts(&mints)?;

    let decimals = MintDecimals { mints: &mints, views: mint_views };
    let compiled = finish(&entries, &limited, &typed, &versions, &decimals)?;
    let canonical = compiled.printed.len() == texts.len() && compiled.printed.iter().zip(texts).all(|(a, b)| a == b);

    match canonical {
        true => Ok(compiled.entries),
        false => Err(Refusal::BadScopeLimit.into()),
    }
}

fn parse_entry(text: &str) -> core::result::Result<EntryText<'_>, Refusal> {
    let (rule, limits) = match text.split_once(" where ") {
        Some((rule, limits)) => (rule, Some(limits)),
        None => (text, None),
    };
    let rule = ScopeRule::parse(rule).map_err(|_| Refusal::BadScopeRule)?;
    let limits: Vec<LimitText<'_>> =
        limits.map(|limits| limits.split(" and ").map(parse_limit).collect()).transpose()?.unwrap_or_default();
    let bounded = limits.len() <= MAX_LIMITS;
    let limitable = limits.is_empty() || matches!(rule, ScopeRule::Interface { .. } | ScopeRule::Implementation { .. });

    match (rule, bounded && limitable) {
        (ScopeRule::Wrapper { .. }, _) => Err(Refusal::BadScopeRule),
        (_, false) => Err(Refusal::BadScopeLimit),
        (_, true) => Ok(EntryText { rule, limits }),
    }
}

fn parse_limit(text: &str) -> core::result::Result<LimitText<'_>, Refusal> {
    let mut parts = text.splitn(3, ' ');
    let (Some(input), Some(op), Some(value)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(Refusal::BadScopeLimit);
    };
    let op = match op {
        "==" => ScopeOp::Equal,
        "<" => ScopeOp::Less,
        "<=" => ScopeOp::AtMost,
        ">" => ScopeOp::Greater,
        ">=" => ScopeOp::AtLeast,
        _ => return Err(Refusal::BadScopeLimit),
    };
    let printable = !value.is_empty() && !value.contains(';') && !value.chars().any(char::is_control);

    match printable && !input.is_empty() {
        true => Ok(LimitText { input, op, value }),
        false => Err(Refusal::BadScopeLimit),
    }
}

/// Finds the interface index of each entry with limits. An `impl:` rule takes a second round,
/// because its version account names the interface.
fn locate<'a>(build: &mut Build<'a>, entries: &[EntryText<'_>]) -> core::result::Result<Vec<LimitedEntry<'a>>, Stop> {
    let positions: Vec<usize> =
        (0..entries.len()).filter(|at| entries.get(*at).is_some_and(|e| !e.limits.is_empty())).collect();
    let first: Vec<Address> = positions
        .iter()
        .map(|at| first_account(build, entries.get(*at).map(|entry| &entry.rule)))
        .collect::<core::result::Result<_, Stop>>()?;
    let first_views = build.require_accounts(&first)?;

    let mut implementations = Vec::new();
    let mut implemented = Vec::new();
    for view in first_views.iter().filter(|view| version::load(view, DocumentKind::Implementation).is_ok()) {
        let implements = implements(view)?;
        let publisher = Address::new_from_array(implements.publisher.0);
        implemented.push(index_address(build, DocumentKind::Interface, &publisher, &implements.name_hash)?);
        implementations.push(Implemented { version: *view.address(), lowest: implements_version(&implements) });
    }

    let implemented_views = build.require_accounts(&implemented)?;

    let mut implemented = implementations.into_iter().zip(implemented_views);
    let limited = positions
        .into_iter()
        .zip(first_views)
        .map(|(entry, view)| match entries.get(entry).map(|entry| entry.rule) {
            Some(ScopeRule::Interface { major, .. }) => {
                Ok(LimitedEntry { entry, interface_index: view, lowest: semver(major, 0, 0), implementation: None })
            }
            _ => {
                let (implemented, interface_index) = implemented.next().ok_or(Refusal::NoDocument)?;
                Ok(LimitedEntry {
                    entry,
                    interface_index,
                    lowest: implemented.lowest,
                    implementation: Some(implemented.version),
                })
            }
        })
        .collect::<core::result::Result<_, Refusal>>()?;

    Ok(limited)
}

struct Implemented {
    version: Address,
    lowest: SemverV1,
}

fn first_account(build: &mut Build<'_>, rule: Option<&ScopeRule<'_>>) -> core::result::Result<Address, Stop> {
    match rule {
        Some(ScopeRule::Interface { organization, name, .. }) => {
            let organization = organization_address(build, organization.as_bytes())?;
            index_address(build, DocumentKind::Interface, &organization, &anchor_lang::sha256(name.as_bytes()))
        }
        Some(ScopeRule::Implementation { organization, name, version }) => {
            let organization = organization_address(build, organization.as_bytes())?;
            let exact = semver(version.major, version.minor, version.patch);
            version_address(
                build,
                DocumentKind::Implementation,
                &organization,
                &anchor_lang::sha256(name.as_bytes()),
                &exact,
            )
        }
        Some(ScopeRule::Organization { .. } | ScopeRule::Wrapper { .. }) | None => Err(Refusal::BadScopeLimit.into()),
    }
}

fn implements(view: &AccountView) -> core::result::Result<intents_spec::wire::DocumentIdV1, Refusal> {
    let data = version::load(view, DocumentKind::Implementation).map_err(|_| Refusal::NoDocument)?;
    let document = version::document(&data).map_err(|_| Refusal::NoDocument)?;
    let implementation = Implementation::parse_published(document).map_err(|_| Refusal::BadDocument)?;

    Ok(*implementation.implements())
}

fn implements_version(id: &intents_spec::wire::DocumentIdV1) -> SemverV1 {
    semver(id.version.major.get(), id.version.minor.get(), id.version.patch.get())
}

fn interface_version(build: &mut Build<'_>, limited: &LimitedEntry<'_>) -> core::result::Result<Address, Stop> {
    let index = IndexAccount::read(limited.interface_index).ok_or(Refusal::NoDocument)?;
    let index = index.index()?;
    let released = index.resolve_caret(&limited.lowest).ok_or(Refusal::VersionNotLive)?;

    version_address(
        build,
        DocumentKind::Interface,
        &index.header.organization,
        &index.header.name_hash,
        &released.version,
    )
}

fn type_limits<'i>(
    interface: &Interface<'i>,
    entry: Option<&EntryText<'_>>,
) -> core::result::Result<Vec<TypedLimit<'i>>, Refusal> {
    let entry = entry.ok_or(Refusal::BadScopeLimit)?;

    entry
        .limits
        .iter()
        .map(|limit| {
            let input = find_input(interface, limit.input)?;
            let kind = input.value_type().map_err(|_| Refusal::BadScopeLimit)?;
            let mint = input.amount_mint().map_err(|_| Refusal::BadScopeLimit)?;
            let unit = interface.amount_unit(mint).map_err(|_| Refusal::BadScopeLimit)?;
            let named = |index: u8| -> core::result::Result<&'i [u8], Refusal> {
                let inputs = interface.inputs().map_err(|_| Refusal::BadScopeLimit)?;
                let input = inputs.get(usize::from(index)).ok_or(Refusal::BadScopeLimit)?;
                interface.text(input.name).map_err(|_| Refusal::BadScopeLimit)
            };
            let unit = match (unit, mint) {
                (AmountUnit::None, _) => LimitUnit::Plain,
                (AmountUnit::Mint(_), ValueRef::Address(address)) => {
                    let addresses = interface.addresses().map_err(|_| Refusal::BadScopeLimit)?;
                    let address = addresses.get(usize::from(address)).ok_or(Refusal::BadScopeLimit)?;
                    LimitUnit::FixedMint(Address::new_from_array(address.0))
                }
                (AmountUnit::Mint(_), ValueRef::Input(input)) => LimitUnit::MintInput(named(input.into())?),
                (AmountUnit::Decimals(_), ValueRef::Input(input)) => LimitUnit::DecimalsInput(named(input.into())?),
                _ => return Err(Refusal::BadScopeLimit),
            };

            Ok(TypedLimit { kind, unit })
        })
        .collect()
}

fn find_input<'i>(interface: &Interface<'i>, name: &str) -> core::result::Result<&'i InputV1, Refusal> {
    let inputs = interface.inputs().map_err(|_| Refusal::BadScopeLimit)?;

    inputs
        .iter()
        .find(|input| interface.text(input.name).is_ok_and(|text| text == name.as_bytes()))
        .ok_or(Refusal::BadScopeLimit)
}

/// The value of the `==` limit on `name` in the same entry, which names an amount's unit.
fn sibling<'t>(entry: &EntryText<'t>, name: &[u8]) -> core::result::Result<&'t str, Refusal> {
    entry
        .limits
        .iter()
        .find(|limit| limit.input.as_bytes() == name && limit.op == ScopeOp::Equal)
        .map(|limit| limit.value)
        .ok_or(Refusal::BadScopeLimit)
}

fn mint_of(entry: &EntryText<'_>, unit: LimitUnit<'_>) -> core::result::Result<Option<Address>, Refusal> {
    match unit {
        LimitUnit::Plain | LimitUnit::DecimalsInput(_) => Ok(None),
        LimitUnit::FixedMint(mint) => Ok(Some(mint)),
        LimitUnit::MintInput(name) => parse_address(sibling(entry, name)?).map(Some),
    }
}

/// The SPL mints whose decimals an amount limit prints, once each.
fn amount_mints(
    entries: &[EntryText<'_>],
    limited: &[LimitedEntry<'_>],
    typed: &[Vec<TypedLimit<'_>>],
) -> core::result::Result<Vec<Address>, Refusal> {
    let mut mints: Vec<Address> = Vec::new();
    for (limited, typed) in limited.iter().zip(typed) {
        let entry = entries.get(limited.entry).ok_or(Refusal::BadScopeLimit)?;
        for limit in typed {
            let Some(mint) = mint_of(entry, limit.unit)? else { continue };
            if mint.to_bytes() != NATIVE_MINT.0 && !mints.contains(&mint) {
                mints.push(mint);
            }
        }
    }

    Ok(mints)
}

struct MintDecimals<'m> {
    mints: &'m [Address],
    views: &'m [AccountView],
}

impl MintDecimals<'_> {
    fn of(&self, mint: &Address) -> core::result::Result<u8, Refusal> {
        let spec_mint = intents_spec::Address(mint.to_bytes());
        if spec_mint == NATIVE_MINT {
            return mint_decimals(&spec_mint, None).ok_or(Refusal::NoMint);
        }

        let position = self.mints.iter().position(|known| known == mint).ok_or(Refusal::NoMint)?;
        let view = self.views.get(position).ok_or(Refusal::NoMint)?;
        let data = view.try_borrow().map_err(|_| Refusal::NoMint)?;
        let owner = intents_spec::Address(view.owner().to_bytes());

        mint_decimals(&spec_mint, Some(MintAccount { owner: &owner, data: &data })).ok_or(Refusal::NoMint)
    }
}

struct Finished {
    entries: CompiledEntries,
    printed: Vec<String>,
}

fn finish(
    entries: &[EntryText<'_>],
    limited: &[LimitedEntry<'_>],
    typed: &[Vec<TypedLimit<'_>>],
    versions: &[Address],
    decimals: &MintDecimals<'_>,
) -> core::result::Result<Finished, Stop> {
    let mut compiled = CompiledEntries { args: Vec::new(), version_accounts: Vec::new() };
    let mut printed: Vec<String> = Vec::new();
    let mut limited = limited.iter().zip(typed).zip(versions).peekable();

    for (at, entry) in entries.iter().enumerate() {
        let rule = entry.rule.to_string();
        let Some(((this, typed), interface_version)) = limited.next_if(|((this, _), _)| this.entry == at) else {
            printed.push(rule.clone());
            compiled.args.push(ScopeEntryArgs { rule, limits: Vec::new(), interface: None, implementation: None });
            continue;
        };

        let interface = Some(account_position(&mut compiled.version_accounts, *interface_version)?);
        let implementation =
            this.implementation.map(|version| account_position(&mut compiled.version_accounts, version)).transpose()?;
        let encoded: Vec<EncodedLimit> = entry
            .limits
            .iter()
            .zip(typed)
            .map(|(limit, typed)| encode_limit(entry, limit, typed, decimals))
            .collect::<core::result::Result<_, _>>()?;
        let limits: Vec<String> = encoded.iter().map(|limit| limit.text.clone()).collect();

        printed.push(format!("{rule} where {}", limits.join(" and ")));
        let limits = encoded.into_iter().map(|limit| limit.args).collect();
        compiled.args.push(ScopeEntryArgs { rule, limits, interface, implementation });
    }

    Ok(Finished { entries: compiled, printed })
}

fn account_position(accounts: &mut Vec<Address>, address: Address) -> core::result::Result<u8, Refusal> {
    let position = match accounts.iter().position(|known| *known == address) {
        Some(position) => position,
        None => {
            accounts.push(address);
            accounts.len().saturating_sub(1)
        }
    };

    u8::try_from(position).map_err(|_| Refusal::BadScopeLimit)
}

struct EncodedLimit {
    args: ScopeLimitArgs,
    text: String,
}

fn encode_limit(
    entry: &EntryText<'_>,
    limit: &LimitText<'_>,
    typed: &TypedLimit<'_>,
    decimals: &MintDecimals<'_>,
) -> core::result::Result<EncodedLimit, Refusal> {
    let places = match typed.unit {
        LimitUnit::Plain => None,
        LimitUnit::DecimalsInput(name) => Some(parse_unsigned(sibling(entry, name)?, 0, 1)?.digits),
        LimitUnit::FixedMint(_) | LimitUnit::MintInput(_) => {
            let mint = mint_of(entry, typed.unit)?.ok_or(Refusal::BadScopeLimit)?;
            Some(u128::from(decimals.of(&mint)?))
        }
    };
    let places = places.map(u8::try_from).transpose().map_err(|_| Refusal::BadScopeLimit)?;
    let printed = print_value(typed.kind, limit.value, places)?;
    let op = match limit.op {
        ScopeOp::Equal => "==",
        ScopeOp::Less => "<",
        ScopeOp::AtMost => "<=",
        ScopeOp::Greater => ">",
        ScopeOp::AtLeast => ">=",
    };
    let args = ScopeLimitArgs {
        input: anchor_lang::sha256(limit.input.as_bytes()),
        value: printed.value,
        operator: u8::from(limit.op),
        value_type: u8::from(typed.kind),
    };

    Ok(EncodedLimit { args, text: format!("{} {op} {}", limit.input, printed.text) })
}

/// A limit value as the registry stores it, and as the text prints it.
struct PrintedValue {
    value: [u8; 32],
    text: String,
}

fn print_value(kind: ValueType, text: &str, places: Option<u8>) -> core::result::Result<PrintedValue, Refusal> {
    if kind.array {
        return Err(Refusal::BadScopeLimit);
    }

    match kind.base {
        BaseType::Bool => {
            let value = match text {
                "true" => 1,
                "false" => 0,
                _ => return Err(Refusal::BadScopeLimit),
            };

            Ok(PrintedValue { value: padded(&[value])?, text: text.into() })
        }
        BaseType::Address | BaseType::Mint => {
            let address = parse_address(text)?;

            Ok(PrintedValue { value: address.to_bytes(), text: base58(&intents_spec::Address(address.to_bytes())) })
        }
        BaseType::String => Ok(PrintedValue { value: anchor_lang::sha256(text.as_bytes()), text: text.into() }),
        BaseType::Bytes => {
            let bytes = parse_hex(text)?;

            Ok(PrintedValue { value: anchor_lang::sha256(&bytes), text: text.into() })
        }
        BaseType::U8 | BaseType::U16 | BaseType::U32 | BaseType::U64 | BaseType::U128 => {
            let width = kind.base.integer_len().ok_or(Refusal::BadScopeLimit)?;
            let parsed = parse_unsigned(text, places.unwrap_or(0), width)?;

            Ok(PrintedValue {
                value: padded(parsed.bytes.get(..width).ok_or(Refusal::BadScopeLimit)?)?,
                text: parsed.text,
            })
        }
        BaseType::I8 | BaseType::I16 | BaseType::I32 | BaseType::I64 | BaseType::I128 => {
            let width = kind.base.integer_len().ok_or(Refusal::BadScopeLimit)?;
            print_signed(text, places, width)
        }
        BaseType::Intent | BaseType::StatedIntent => Err(Refusal::BadScopeLimit),
    }
}

fn padded(bytes: &[u8]) -> core::result::Result<[u8; 32], Refusal> {
    let mut value = [0; 32];
    value.get_mut(..bytes.len()).ok_or(Refusal::BadScopeLimit)?.copy_from_slice(bytes);

    Ok(value)
}

struct ParsedUnsigned {
    digits: u128,
    bytes: [u8; 16],
    text: String,
}

/// A decimal with at most `places` digits after the point, in the form that `with_decimals`
/// prints, which fits in `width` bytes. `places` is zero for an integer.
fn parse_unsigned(text: &str, places: u8, width: usize) -> core::result::Result<ParsedUnsigned, Refusal> {
    let digits = decimal_digits(text, Some(places)).ok_or(Refusal::BadScopeLimit)?;
    let value: u128 = digits.parse().map_err(|_| Refusal::BadScopeLimit)?;
    let bytes = value.to_le_bytes();
    if bytes.get(width..).is_some_and(|high| high.iter().any(|byte| *byte != 0)) {
        return Err(Refusal::BadScopeLimit);
    }

    Ok(ParsedUnsigned { digits: value, bytes, text: decimal_text(value, places) })
}

fn print_signed(text: &str, places: Option<u8>, width: usize) -> core::result::Result<PrintedValue, Refusal> {
    let (negative, magnitude) = match text.strip_prefix('-') {
        Some(magnitude) => (true, magnitude),
        None => (false, text),
    };
    let parsed = parse_unsigned(magnitude, places.unwrap_or(0), 16)?;
    let magnitude = i128::try_from(parsed.digits).map_err(|_| Refusal::BadScopeLimit)?;
    let value = match negative {
        true if magnitude == 0 => return Err(Refusal::BadScopeLimit),
        true => magnitude.checked_neg().ok_or(Refusal::BadScopeLimit)?,
        false => magnitude,
    };
    let bytes = value.to_le_bytes();
    let fill = if negative { 0xff } else { 0 };
    let sign_holds =
        bytes.get(width.checked_sub(1).ok_or(Refusal::BadScopeLimit)?).is_some_and(|top| (top & 0x80 != 0) == negative);
    if !sign_holds || bytes.get(width..).is_some_and(|high| high.iter().any(|byte| *byte != fill)) {
        return Err(Refusal::BadScopeLimit);
    }

    let sign = if negative { "-" } else { "" };

    Ok(PrintedValue {
        value: padded(bytes.get(..width).ok_or(Refusal::BadScopeLimit)?)?,
        text: format!("{sign}{}", parsed.text),
    })
}

fn decimal_text(value: u128, places: u8) -> String {
    with_decimals(value.to_string(), Some(places))
}

fn parse_address(text: &str) -> core::result::Result<Address, Refusal> {
    let mut bytes = [0; 32];
    five8::decode_32(text, &mut bytes).map_err(|_| Refusal::BadScopeLimit)?;
    let canonical = base58(&intents_spec::Address(bytes)) == text;

    match canonical {
        true => Ok(Address::new_from_array(bytes)),
        false => Err(Refusal::BadScopeLimit),
    }
}

/// Lowercase hex, two digits for each byte.
fn parse_hex(text: &str) -> core::result::Result<Vec<u8>, Refusal> {
    let nibble = |byte: u8| match byte {
        b'0'..=b'9' => byte.checked_sub(b'0'),
        b'a'..=b'f' => byte.checked_sub(b'a').and_then(|value| value.checked_add(10)),
        _ => None,
    };

    text.as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [high, low] => nibble(*high)?.checked_mul(16)?.checked_add(nibble(*low)?),
            _ => None,
        })
        .collect::<Option<Vec<u8>>>()
        .ok_or(Refusal::BadScopeLimit)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The forms that a scope limit accepts are the ones that `with_decimals` prints.
    #[test]
    fn an_unsigned_limit_takes_only_the_printed_form() {
        let parsed = |text: &str, places: u8| parse_unsigned(text, places, 16).map(|parsed| parsed.digits).ok();

        assert_eq!(parsed("0", 0), Some(0));
        assert_eq!(parsed("10", 0), Some(10));
        assert_eq!(parsed("1.5", 6), Some(1_500_000));
        assert_eq!(parsed("0.000001", 6), Some(1));
        assert_eq!(parsed("12.34", 2), Some(1234));

        for refused in ["", "01", "00", "1.", ".5", "1.50", "1.0", "0.0", "+1", "-1", " 1", "1e3", "1_000", "١"] {
            assert_eq!(parsed(refused, 6), None, "{refused}");
        }

        assert_eq!(parsed("1.5", 0), None);
        assert_eq!(parsed("0.0000001", 6), None);
    }

    #[test]
    fn an_unsigned_limit_fits_its_width() {
        assert!(parse_unsigned("255", 0, 1).is_ok());
        assert!(parse_unsigned("256", 0, 1).is_err());
        assert!(parse_unsigned(&u128::MAX.to_string(), 0, 16).is_ok());
        assert!(parse_unsigned("340282366920938463463374607431768211456", 0, 16).is_err());
    }
}
