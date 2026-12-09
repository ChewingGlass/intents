//! The text round trip of the definitions lint: for each implementation, sample intents render their
//! message, and the reader reads each value back (`DESIGN.md`, 4.1, rule 3). The samples hold the
//! values that broke texts before: labels and strings with separators, quotes and template words,
//! empty values, and the bounds of each integer type. A message that reads back another value for
//! a sample fails the lint.

use serde_json::{json, Map, Value as Json};

use sdp_intents_compiler::{Catalog, IdRange};
use sdp_intents_engine::{AccountData, Chain, Payers, Recipe};
use sdp_intents_planner::json::from_base58;
use sdp_intents_render::parse::{decimal_digits, read_template, Printed};
use sdp_intents_render::{base58, Column, Name, NameSource, Value, Values};
use sdp_intents_spec::labels::check_label_for_address;
use sdp_intents_spec::mint::{DECIMALS_OFFSET, MINT_LEN, NATIVE_MINT};
use sdp_intents_spec::token::TOKEN_PROGRAM;
use sdp_intents_spec::unambiguous::Slot;
use sdp_intents_spec::{Address, BaseType, Interface, Placeholder, RecipeKind, ValueType};

/// How many sample intents each implementation renders.
const SAMPLES: u64 = 48;

/// Labels that once let one text name two addresses. Each is a valid book label.
const HOSTILE_LABELS: [&str; 10] = [
    "bob; memo hi",
    "a, b",
    "X in Orca pool Y",
    "my vault",
    "(set by a later step)",
    "\"quoted\"",
    "back\\slash",
    "1.5",
    "true",
    "bob ( x",
];

/// Strings that once let one text name two intents.
const HOSTILE_STRINGS: [&str; 13] = [
    "",
    "none",
    "BONK",
    "Bonk Inu",
    "A (B) x",
    "a, b",
    "x; memo y",
    "\"quoted\"",
    "back\\slash",
    "(set by a later step)",
    "true",
    "1.5",
    "chewing.glass/token.transfer@1.0.0",
];

/// The text that a nested intent's block holds in the samples.
const NESTED: &str = "chewing.glass/system.token.transfer@1.0.0\ntransfer 1 SOL from a to b\nChecked: none";

/// The owner of the samples' book.
const BOOK_OWNER: Address = Address([9; 32]);

/// Renders sample intents of the implementation that `definition` holds, and reads each value back.
/// `Ok` for an implementation of a read, which no person signs.
pub fn check(catalog: &Catalog, definition: &str) -> Result<(), String> {
    let source: Json = serde_json::from_str(definition).map_err(|error| error.to_string())?;
    let field = |key: &str| source.get(key).and_then(Json::as_str).map(str::to_owned);
    let (Some(id), Some(version), Some(implements)) = (field("id"), field("version"), field("implements")) else {
        return Ok(());
    };
    let range = IdRange::parse(&implements).map_err(|error| error.to_string())?;
    let Some(interface) = catalog.interface(&range) else { return Ok(()) };
    let view = Interface::parse(&interface.bytes).map_err(|error| error.to_string())?;

    if view.is_read() {
        return Ok(());
    }

    let applies = source.get("applies").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default();
    let implementation = format!("{id}@{version}");
    let own_inputs = own_inputs(catalog, &implementation)?;
    let sample = Sample { implementation, interface: &implements, view: &view, applies, own_inputs };

    (0..SAMPLES).try_for_each(|seed| sample.check(catalog, &mut Random(seed)))
}

/// One implementation that the round trip samples, with its interface.
struct Sample<'s> {
    implementation: String,
    interface: &'s str,
    view: &'s Interface<'s>,
    /// The implementation's `applies` checks, which a sample keeps so that its intent binds.
    applies: &'s [Json],
    own_inputs: Vec<OwnInput>,
}

/// An input that the implementation declares (spec 1.14). It is optional.
struct OwnInput {
    name: String,
    value_type: ValueType,
}

fn own_inputs(catalog: &Catalog, implementation: &str) -> Result<Vec<OwnInput>, String> {
    let range = IdRange::parse(implementation).map_err(|error| error.to_string())?;
    let Some(compiled) = catalog.implementation(&range) else { return Ok(Vec::new()) };
    let view = sdp_intents_spec::Implementation::parse(&compiled.bytes).map_err(|error| error.to_string())?;
    let inputs = view.implementation_inputs().map_err(|error| error.to_string())?;

    inputs
        .iter()
        .map(|input| {
            let name = view.text(input.name).map_err(|error| error.to_string())?;
            let value_type = input.value_type().map_err(|error| error.to_string())?;

            Ok(OwnInput { name: String::from_utf8_lossy(name).into_owned(), value_type })
        })
        .collect()
}

impl Sample<'_> {
    fn check(&self, catalog: &Catalog, random: &mut Random) -> Result<(), String> {
        let mut book = Book::default();
        let intent = self.intent(random, &mut book)?;
        let compiled = catalog.compile_intent(&intent.to_string()).map_err(|report| format!("{report:?}"))?;
        let (fee, rent) = (Address([7; 32]), Address([8; 32]));
        let payers = Payers { fee: &fee, rent: &rent };
        let recipe = Recipe::parse(&compiled.interface.bytes, &compiled.implementation.bytes, &compiled.bytes, payers)
            .map_err(|error| format!("{error:?}"))?;

        if recipe.implementation().recipe().map_err(|error| error.to_string())? == RecipeKind::Read {
            return Ok(());
        }

        let outputs = self.outputs(random, &mut book)?;
        let intents = vec![NESTED.to_owned(); self.intent_outputs()?];
        let names = book.names();
        let mints = Mints::new();
        let values = Values {
            recipe: &recipe,
            chain: &mints,
            outputs: &outputs,
            intents: &intents,
            stated_intent: Some(NESTED),
            names: &names,
            unbound: 0,
        };

        read_back(&values, self.view, &book)
    }

    /// An intent of the implementation with a sample value for each input.
    fn intent(&self, random: &mut Random, book: &mut Book) -> Result<Json, String> {
        let inputs = self.view.inputs().map_err(|error| error.to_string())?;
        let inputs = inputs
            .iter()
            .map(|input| {
                let name = self.view.text(input.name).map_err(|error| error.to_string())?;
                let value_type = input.value_type().map_err(|error| error.to_string())?;
                let stated = value_type.base == BaseType::StatedIntent;
                let value = match (stated, input.optional() && random.below(3) == 0) {
                    (true, _) => stated_intent(),
                    (false, true) => Json::Null,
                    (false, false) => sample_json(value_type, random, book),
                };

                Ok((String::from_utf8_lossy(name).into_owned(), value))
            })
            .collect::<Result<Map<String, Json>, String>>()?;
        let own = self.own_inputs.iter().map(|input| {
            let value = match random.below(3) {
                0 => Json::Null,
                _ => sample_json(input.value_type, random, book),
            };

            (input.name.clone(), value)
        });
        let inputs: Map<String, Json> = inputs.into_iter().chain(own.collect::<Vec<_>>()).collect();
        let inputs = self.applies.iter().fold(inputs, kept);

        Ok(json!({
            "spec": "sdp-intents@1.0",
            "kind": "intent",
            "interface": self.interface,
            "implementation": self.implementation,
            "inputs": inputs,
        }))
    }

    /// Each output of the interface in borsh, as a builder returns it.
    fn outputs(&self, random: &mut Random, book: &mut Book) -> Result<Vec<u8>, String> {
        let outputs = self.view.outputs().map_err(|error| error.to_string())?;

        outputs
            .iter()
            .map(|output| {
                let value_type = output.value_type().map_err(|error| error.to_string())?;
                let absent = output.optional() && random.below(3) == 0;

                Ok(match (output.optional(), absent) {
                    (true, true) => vec![0],
                    (true, false) => [vec![1], borsh(value_type, random, book)].concat(),
                    (false, _) => borsh(value_type, random, book),
                })
            })
            .collect::<Result<Vec<_>, String>>()
            .map(|outputs| outputs.concat())
    }

    fn intent_outputs(&self) -> Result<usize, String> {
        let outputs = self.view.outputs().map_err(|error| error.to_string())?;

        Ok(outputs.iter().filter(|output| output.value_type().is_ok_and(|kind| kind.base == BaseType::Intent)).count())
    }
}

/// `inputs` with the input that `check` names set so that the check holds.
fn kept(mut inputs: Map<String, Json>, check: &Json) -> Map<String, Json> {
    let name = check.get("value").and_then(Json::as_str).and_then(|value| value.strip_prefix("{inputs."));
    let Some(name) = name.and_then(|name| name.strip_suffix('}')) else { return inputs };
    let bound = |key: &str| check.get(key).and_then(Json::as_str).and_then(|bound| bound.parse::<u128>().ok());
    let held = inputs.get(name).and_then(Json::as_str).and_then(|held| held.parse::<u128>().ok());

    let kept = match (check.get("equals"), check.get("present").and_then(Json::as_bool), check.get("notEquals")) {
        (Some(equals), _, _) => Some(equals.clone()),
        (None, Some(false), _) => Some(Json::Null),
        (None, Some(true), _) if inputs.get(name).is_none_or(Json::is_null) => {
            Some(Json::String(base58(&Address([3; 32]))))
        }
        (None, _, Some(other)) if inputs.get(name) == Some(other) => Some(Json::String(base58(&Address([4; 32])))),
        _ => match (held, bound("atLeast"), bound("atMost")) {
            (Some(held), Some(least), _) if held < least => Some(Json::String(least.to_string())),
            (Some(held), _, Some(most)) if held > most => Some(Json::String(most.to_string())),
            _ => None,
        },
    };

    if let Some(kept) = kept {
        inputs.insert(name.to_owned(), kept);
    }

    inputs
}

/// Renders the implementation's message from `values`, reads it back, and compares each value.
fn read_back<C: Chain>(values: &Values<'_, '_, C>, view: &Interface<'_>, book: &Book) -> Result<(), String> {
    let template = values.recipe.implementation().message().map_err(|error| error.to_string())?;
    let text = values.render(template, Column::Message).map_err(|error| format!("{error:?}"))?;
    let implementation_inputs =
        values.recipe.implementation().implementation_inputs().map_err(|error| error.to_string())?;
    let slot = |placeholder: Placeholder<'_>| Slot::of(view, implementation_inputs, placeholder, |_| false);
    let read =
        read_template(template, slot, &text).map_err(|error| format!("`{text}` does not read back: {error:?}"))?;

    read.into_iter().try_for_each(|(placeholder, printed)| {
        let typed = match placeholder {
            Placeholder::Input(index) => values.input(index),
            Placeholder::ImplementationInput(index) => values.implementation_input(index),
            Placeholder::Output(index) => values.output(index),
            Placeholder::Payer(_) | Placeholder::Account(_) | Placeholder::Landed(_) | Placeholder::Event(_) => {
                return Ok(());
            }
        }
        .map_err(|error| format!("{error:?}"))?;
        let held = owned(&typed.value);
        let found = decode(&printed, typed.base, typed.decimals, book);

        match found.as_ref() == Some(&held) {
            true => Ok(()),
            false => Err(format!("`{text}` reads {placeholder:?} as {found:?}, and the intent holds {held:?}")),
        }
    })
}

/// A value that the reader decodes, which owns its text.
#[derive(Debug, PartialEq, Eq)]
enum Read {
    Absent,
    Unsigned(u128),
    Signed(i128),
    Bool(bool),
    Address(Address),
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<Read>),
}

fn owned(value: &Value<'_>) -> Read {
    match value {
        Value::Absent | Value::Unbound => Read::Absent,
        Value::Unsigned(integer) => Read::Unsigned(*integer),
        Value::Signed(integer) => Read::Signed(*integer),
        Value::Bool(flag) => Read::Bool(*flag),
        Value::Address(address) => Read::Address(*address),
        Value::Text(text) => Read::Text((*text).to_owned()),
        Value::Bytes(bytes) => Read::Bytes(bytes.to_vec()),
        Value::List(items) => Read::List(items.iter().map(owned).collect()),
    }
}

/// The value that `printed` names for a value of `base`, or `None` when it names none.
fn decode(printed: &Printed, base: BaseType, decimals: Option<u8>, book: &Book) -> Option<Read> {
    match printed {
        Printed::Omitted => Some(Read::Absent),
        Printed::Token(token) if token == "none" => Some(Read::Absent),
        Printed::List(items) if matches!(items.as_slice(), [Printed::Token(none)] if none == "none") => {
            Some(Read::List(Vec::new()))
        }
        Printed::List(items) => {
            items.iter().map(|item| decode(item, base, decimals, book)).collect::<Option<_>>().map(Read::List)
        }
        Printed::Block(text) => Some(Read::Text(text.clone())),
        Printed::Unbound => None,
        Printed::Named { address, .. } => from_base58(address).map(Read::Address),
        Printed::Quoted(text) => decode_quoted(text, base, book),
        Printed::Token(token) => decode_token(token, base, decimals, book),
    }
}

fn decode_quoted(text: &str, base: BaseType, book: &Book) -> Option<Read> {
    match base {
        BaseType::String => Some(Read::Text(text.to_owned())),
        BaseType::Bytes => text.is_empty().then(|| Read::Bytes(Vec::new())),
        BaseType::Address | BaseType::Mint => book.address(text).map(Read::Address),
        BaseType::U8
        | BaseType::U16
        | BaseType::U32
        | BaseType::U64
        | BaseType::U128
        | BaseType::I8
        | BaseType::I16
        | BaseType::I32
        | BaseType::I64
        | BaseType::I128
        | BaseType::Bool
        | BaseType::Intent
        | BaseType::StatedIntent => None,
    }
}

fn decode_token(token: &str, base: BaseType, decimals: Option<u8>, book: &Book) -> Option<Read> {
    let unsigned = || decimal_digits(token, decimals)?.parse().ok();

    match base {
        BaseType::String => Some(Read::Text(token.to_owned())),
        BaseType::Bool => ["false", "true"].iter().position(|flag| *flag == token).map(|flag| Read::Bool(flag == 1)),
        BaseType::Mint if token == "SOL" => Some(Read::Address(NATIVE_MINT)),
        BaseType::Address | BaseType::Mint => {
            from_base58(token).filter(|_| token.len() >= 32).or_else(|| book.address(token)).map(Read::Address)
        }
        BaseType::Bytes => decode_hex(token).map(Read::Bytes),
        BaseType::U8 | BaseType::U16 | BaseType::U32 | BaseType::U64 | BaseType::U128 => unsigned().map(Read::Unsigned),
        BaseType::I8 | BaseType::I16 | BaseType::I32 | BaseType::I64 | BaseType::I128 => {
            let (negative, digits) = token.strip_prefix('-').map_or((false, token), |digits| (true, digits));
            let magnitude: i128 = decimal_digits(digits, decimals)?.parse().ok()?;

            match negative {
                true => magnitude.checked_neg().map(Read::Signed),
                false => Some(Read::Signed(magnitude)),
            }
        }
        BaseType::Intent | BaseType::StatedIntent => None,
    }
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let pair = |pair: &[u8]| {
        let digits = core::str::from_utf8(pair).ok().filter(|digits| digits.len() == 2)?;

        u8::from_str_radix(digits, 16).ok()
    };

    text.as_bytes().chunks(2).map(pair).collect()
}

/// A stated intent input of the samples: a SOL transfer.
fn stated_intent() -> Json {
    json!({
        "interface": "chewing.glass/token.transfer@^1",
        "implementation": "chewing.glass/system.token.transfer@^1",
        "inputs": {
            "from": base58(&Address([1; 32])),
            "to": base58(&Address([2; 32])),
            "mint": base58(&NATIVE_MINT),
            "amount": "1",
        },
    })
}

fn sample_json(value_type: ValueType, random: &mut Random, book: &mut Book) -> Json {
    if !value_type.array {
        return sample_base(value_type.base, random, book);
    }

    Json::Array((0..random.below(4)).map(|_| sample_base(value_type.base, random, book)).collect())
}

fn sample_base(base: BaseType, random: &mut Random, book: &mut Book) -> Json {
    match base {
        BaseType::Bool => Json::Bool(random.below(2) == 0),
        BaseType::Address | BaseType::Mint => {
            let address = match random.below(6) {
                0 if base == BaseType::Mint => NATIVE_MINT,
                1 => Address(core::array::from_fn(|at| if at == 31 { random.next_u8() } else { 0 })),
                _ => Address(random.bytes()),
            };

            if random.below(2) == 0 {
                book.label(address, random);
            }

            Json::String(base58(&address))
        }
        BaseType::String => Json::String(match random.below(3) {
            0 => random.printable(12),
            _ => random.pick(&HOSTILE_STRINGS).copied().unwrap_or_default().to_owned(),
        }),
        BaseType::Bytes => {
            let bytes: Vec<u8> = (0..random.below(4)).map(|_| random.next_u8()).collect();

            Json::String(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
        }
        BaseType::Intent | BaseType::StatedIntent => Json::Null,
        BaseType::U8 | BaseType::U16 | BaseType::U32 | BaseType::U64 | BaseType::U128 => {
            Json::String(sample_unsigned(base, random).to_string())
        }
        BaseType::I8 | BaseType::I16 | BaseType::I32 | BaseType::I64 | BaseType::I128 => {
            Json::String(sample_signed(base, random).to_string())
        }
    }
}

/// The largest value of the unsigned type as wide as `base`.
fn unsigned_max(base: BaseType) -> u128 {
    let bits = base.integer_len().and_then(|len| u32::try_from(len.saturating_mul(8)).ok()).unwrap_or(128);

    u128::MAX.checked_shr(128u32.saturating_sub(bits)).unwrap_or(u128::MAX)
}

/// An unsigned integer of `base`: a bound, a small value, or any value of its width.
fn sample_unsigned(base: BaseType, random: &mut Random) -> u128 {
    let max = unsigned_max(base);

    match random.below(4) {
        0 => 0,
        1 => max,
        2 => u128::from(random.below(1_000_000)).min(max),
        _ => random.wide() & max,
    }
}

/// A signed integer of `base`: a bound, a small negative value, or any value of its width.
fn sample_signed(base: BaseType, random: &mut Random) -> i128 {
    let max = i128::try_from(unsigned_max(base).checked_shr(1).unwrap_or(0)).unwrap_or(i128::MAX);
    let magnitude = i128::try_from(random.wide() & unsigned_max(base).checked_shr(1).unwrap_or(0)).unwrap_or(0);

    match random.below(4) {
        0 => max.checked_neg().and_then(|negative| negative.checked_sub(1)).unwrap_or(i128::MIN),
        1 => max,
        2 => i128::from(random.below(1_000)).checked_neg().unwrap_or(0),
        _ => magnitude,
    }
}

fn borsh(value_type: ValueType, random: &mut Random, book: &mut Book) -> Vec<u8> {
    let item = |random: &mut Random, book: &mut Book| match value_type.base == BaseType::Intent {
        true => random.bytes().to_vec(),
        false => borsh_of(&sample_base(value_type.base, random, book), value_type.base),
    };

    if !value_type.array {
        return item(random, book);
    }

    let count = random.below(3);
    let items: Vec<u8> = (0..count).flat_map(|_| item(random, book)).collect();

    [u32::try_from(count).unwrap_or(0).to_le_bytes().to_vec(), items].concat()
}

fn borsh_of(json: &Json, base: BaseType) -> Vec<u8> {
    let text = json.as_str().unwrap_or_default();
    let prefixed = |bytes: &[u8]| [u32::try_from(bytes.len()).unwrap_or(0).to_le_bytes().as_slice(), bytes].concat();
    let width = base.integer_len().unwrap_or(0);

    match base {
        BaseType::Bool => vec![u8::from(json.as_bool().unwrap_or(false))],
        BaseType::Address | BaseType::Mint => from_base58(text).map(|address| address.0.to_vec()).unwrap_or_default(),
        BaseType::String => prefixed(text.as_bytes()),
        BaseType::Bytes => prefixed(&decode_hex(text).unwrap_or_default()),
        BaseType::Intent | BaseType::StatedIntent => Vec::new(),
        BaseType::U8 | BaseType::U16 | BaseType::U32 | BaseType::U64 | BaseType::U128 => {
            text.parse::<u128>().unwrap_or(0).to_le_bytes().get(..width).unwrap_or_default().to_vec()
        }
        BaseType::I8 | BaseType::I16 | BaseType::I32 | BaseType::I64 | BaseType::I128 => {
            text.parse::<i128>().unwrap_or(0).to_le_bytes().get(..width).unwrap_or_default().to_vec()
        }
    }
}

/// The signer's book of a sample: hostile labels for some of its addresses, each label once.
#[derive(Default)]
struct Book {
    entries: Vec<(Address, String)>,
}

impl Book {
    fn label(&mut self, address: Address, random: &mut Random) {
        let Some(label) = random.pick(&HOSTILE_LABELS) else { return };
        let taken = |entry: &(Address, String)| entry.0 == address || entry.1.eq_ignore_ascii_case(label);

        if !self.entries.iter().any(taken) {
            self.entries.push((address, (*label).to_owned()));
        }
    }

    fn names(&self) -> Vec<Name> {
        let name = |(address, label): &(Address, String)| Name {
            address: *address,
            label: label.clone(),
            source: NameSource::SignersBook { owner: BOOK_OWNER },
        };

        self.entries.iter().map(name).collect()
    }

    /// The address that the book labels `label`, when the renderer prints that label for it.
    fn address(&self, label: &str) -> Option<Address> {
        let printed = |(address, entry): &&(Address, String)| {
            entry == label && check_label_for_address(address, entry, Some(&BOOK_OWNER)).is_ok()
        };

        self.entries.iter().find(printed).map(|(address, _)| *address)
    }
}

/// A chain where every address but SOL is a mint of SPL Token, with decimals that its last byte
/// sets.
struct Mints {
    data: Vec<[u8; MINT_LEN]>,
}

impl Mints {
    fn new() -> Self {
        let mint = |decimals: u8| {
            core::array::from_fn(|at| match at {
                DECIMALS_OFFSET => decimals,
                45 => 1,
                _ => 0,
            })
        };

        Self { data: (0..13).map(mint).collect() }
    }
}

impl Chain for Mints {
    fn account(&self, address: &Address) -> Option<AccountData<'_>> {
        let decimals = address.0.last().map_or(0, |last| last.checked_rem(13).unwrap_or(0));
        let data = self.data.get(usize::from(decimals))?;

        Some(AccountData { owner: &TOKEN_PROGRAM, data, lamports: 1 })
    }
}

/// SplitMix64, so each lint run renders the same samples.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);

        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next().checked_rem(bound).unwrap_or(0)
    }

    fn pick<'i, T>(&mut self, items: &'i [T]) -> Option<&'i T> {
        let at = usize::try_from(self.below(u64::try_from(items.len()).ok()?)).ok()?;

        items.get(at)
    }

    fn next_u8(&mut self) -> u8 {
        self.next().to_le_bytes().first().copied().unwrap_or(0)
    }

    fn wide(&mut self) -> u128 {
        u128::from(self.next()).checked_shl(64).unwrap_or(0) | u128::from(self.next())
    }

    fn bytes(&mut self) -> [u8; 32] {
        core::array::from_fn(|_| self.next_u8())
    }

    fn printable(&mut self, longest: u64) -> String {
        let character = |random: &mut Self| u8::try_from(random.below(95)).ok().and_then(|at| b' '.checked_add(at));

        (0..self.below(longest.saturating_add(1))).filter_map(|_| character(self).map(char::from)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_decodes_only_to_the_address_that_the_book_prints_it_for() {
        let mut book = Book::default();
        let labelled = Address([5; 32]);
        book.entries.push((labelled, "1.5".to_owned()));
        book.entries.push((Address([6; 32]), "none".to_owned()));

        assert_eq!(decode_token("1.5", BaseType::Address, None, &book), Some(Read::Address(labelled)));
        assert_eq!(decode_token("1.5", BaseType::U64, Some(1), &book), Some(Read::Unsigned(15)));
        assert_eq!(decode(&Printed::Token("none".into()), BaseType::Address, None, &book), Some(Read::Absent));
        assert_eq!(decode_token("SOL", BaseType::Address, None, &book), None);
        assert_eq!(decode_token("SOL", BaseType::Mint, None, &book), Some(Read::Address(NATIVE_MINT)));
    }

    #[test]
    fn a_signed_amount_and_bytes_decode_to_their_values() {
        let book = Book::default();

        assert_eq!(decode_token("-0.5", BaseType::I64, Some(1), &book), Some(Read::Signed(-5)));
        assert_eq!(decode_token("0a1b", BaseType::Bytes, None, &book), Some(Read::Bytes(vec![10, 27])));
        assert_eq!(decode_quoted("", BaseType::Bytes, &book), Some(Read::Bytes(Vec::new())));
    }
}
