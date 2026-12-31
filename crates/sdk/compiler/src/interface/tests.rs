use super::*;
use crate::diagnostic::Code;
use crate::test_support::{edit, one_line, publishers, TOKEN_TRANSFER};
use intents_spec::Interface;
#[test]
fn compiles_token_transfer() {
    let compiled = compile_interface(TOKEN_TRANSFER, &publishers()).unwrap();
    let interface = Interface::parse(&compiled.bytes).unwrap();

    assert_eq!(interface.name().unwrap(), b"token.transfer");
    assert_eq!(interface.display().unwrap().as_bytes(), b"Send {i3} {i2} to {i1}");
    assert_eq!(interface.inputs().unwrap().len(), 5);
    assert_eq!(interface.post_conditions().unwrap().len(), 2);
    assert_eq!(
        compiled.schema.inputs.iter().map(|input| input.name.as_str()).collect::<Vec<_>>(),
        ["from", "to", "mint", "amount", "memo"]
    );
}

#[test]
fn suggests_a_value_type_for_a_typo() {
    let text = edit(TOKEN_TRANSFER, r#""type": "mint""#, r#""type": "mnit""#);
    let report = compile_interface(&text, &publishers()).unwrap_err();

    assert_eq!(report.codes(), [Code::InvalidValue]);
    assert!(report.render("token.transfer/1.0.0.json", &text).contains("did you mean `mint`?"));
}

#[test]
fn an_amount_display_must_name_a_mint() {
    let text = edit(TOKEN_TRANSFER, r#""mint": "{inputs.mint}" } }"#, r#""mint": "{inputs.to}" } }"#);
    let report = compile_interface(&text, &publishers()).unwrap_err();

    assert_eq!(report.diagnostics.first().unwrap().pointer, "/inputs/3/display/amount/mint");
}

#[test]
fn an_amount_display_takes_its_decimals_from_a_u8() {
    let text = edit(TOKEN_TRANSFER, r#""mint": "{inputs.mint}" } }"#, r#""decimals": "{inputs.to}" } }"#);
    let report = compile_interface(&text, &publishers()).unwrap_err();

    assert_eq!(report.diagnostics.first().unwrap().pointer, "/inputs/3/display/amount/decimals");
}

#[test]
fn an_interface_cannot_state_invokes_only() {
    let text =
        edit(TOKEN_TRANSFER, r#"{ "noOtherOutflows": { "from": "{inputs.from}" } }"#, r#"{ "invokesOnly": [] }"#);
    let report = compile_interface(&text, &publishers()).unwrap_err();

    assert_eq!(report.codes(), [Code::InvalidValue]);
}

const QUOTE: &str = r#"{
  "spec": "intents@1", "kind": "interface", "id": "chewing.glass/token.transfer.quote", "version": "1.0.0",
  "read": true,
  "inputs": [
    { "name": "mint", "type": "mint" },
    { "name": "amount", "type": "u64" },
    { "name": "slippageBps", "type": "u16", "default": "50" }
  ],
  "outputs": [{ "name": "fee", "type": "u64" }],
  "display": "Quote fee of {inputs.amount} {inputs.mint}",
  "postConditions": []
}"#;

/// `token.transfer` with a read that fills `amount`, a default memo, and a fresh key for `to`.
fn sourced_transfer() -> String {
    let text = edit(
        TOKEN_TRANSFER,
        r#""inputs": ["#,
        r#""reads": [{ "name": "quote", "interface": "chewing.glass/token.transfer.quote@^1",
                       "inputs": { "mint": "{inputs.mint}", "amount": "{inputs.amount}" } }],
           "inputs": ["#,
    );

    edit(
        &text,
        r#"{ "name": "memo", "type": "string", "optional": true }"#,
        r#"{ "name": "memo", "type": "string", "optional": true, "default": "thanks" }"#,
    )
}

fn quote_catalog() -> Catalog {
    let mut catalog = publishers();
    catalog.compile_interface(QUOTE).unwrap();

    catalog
}

#[test]
fn compiles_reads_and_input_sources() {
    let compiled =
        quote_catalog().compile_interface(&sourced_transfer()).map(|compiled| compiled.bytes.clone()).unwrap();
    let interface = Interface::parse(&compiled).unwrap();
    let [read] = interface.reads().unwrap() else { panic!("the interface states one read") };

    assert_eq!(interface.text(read.name).unwrap(), b"quote");
    assert_eq!(interface.text(read.interface.name).unwrap(), b"token.transfer.quote");
    assert_eq!(interface.read_inputs(read).unwrap().len(), 2);
    assert!(matches!(
        interface.input_source(intents_spec::Index::new(4)),
        Ok(Some(intents_spec::InputSource::Default { value: intents_spec::ValueRef::Literal(_), .. }))
    ));
    assert_eq!(interface.input_source(intents_spec::Index::new(0)), Ok(None));
}

#[test]
fn a_read_input_default_compiles_in_the_read_interface() {
    let compiled = publishers().compile_interface(QUOTE).map(|compiled| compiled.bytes.clone()).unwrap();
    let interface = Interface::parse(&compiled).unwrap();

    assert!(interface.is_read());
    assert!(interface.input_source(intents_spec::Index::new(2)).unwrap().is_some());
}

#[test]
fn a_source_names_what_exists_with_its_type() {
    let cases = [
        (r#""default": "thanks""#, r#""from": "{reads.missing.outputs.fee}""#, Code::UnknownReference),
        (r#""default": "thanks""#, r#""from": "{reads.quote.outputs.fee}""#, Code::InvalidValue),
        (r#""default": "thanks""#, r#""new": true"#, Code::InvalidValue),
        (r#""default": "thanks""#, r#""default": "{inputs.amount}""#, Code::InvalidValue),
    ];

    for (from, to, code) in cases {
        let text = edit(&sourced_transfer(), from, to);
        let report = quote_catalog().compile_interface(&text).map(|_| ()).unwrap_err();

        assert_eq!(report.codes(), [code], "{to}");
    }
}

#[test]
fn a_read_names_a_read_interface() {
    let mut catalog = quote_catalog();
    catalog.compile_interface(TOKEN_TRANSFER).unwrap();
    let text = edit(&sourced_transfer(), "chewing.glass/token.transfer.quote@^1", "solana.org/token.transfer@^1");
    let text = edit(&text, r#""inputs": { "mint": "{inputs.mint}", "amount": "{inputs.amount}" }"#, r#""inputs": {}"#);
    let report = catalog
        .compile_interface(&text.replace(r#""version": "1.1.0""#, r#""version": "1.2.0""#))
        .map(|_| ())
        .unwrap_err();

    assert_eq!(report.codes(), [Code::InvalidValue]);
}

#[test]
fn a_minor_version_can_add_input_sources() {
    let earlier = publishers().compile_interface(TOKEN_TRANSFER).unwrap().bytes.clone();
    let later_text = sourced_transfer().replace(r#""version": "1.1.0""#, r#""version": "1.2.0""#);
    let later = quote_catalog().compile_interface(&later_text).unwrap().bytes.clone();

    assert_eq!(
        intents_spec::check_minor_successor(&Interface::parse(&earlier).unwrap(), &Interface::parse(&later).unwrap()),
        Ok(())
    );
}

#[test]
fn a_required_input_is_in_the_display_or_filled_or_optional() {
    let hidden =
        edit(TOKEN_TRANSFER, "Send {inputs.amount} {inputs.mint} to {inputs.to}", "Send {inputs.amount} {inputs.mint}");
    let report = publishers().compile_interface(&hidden).map(|_| ()).unwrap_err();
    assert_eq!(report.codes(), [Code::InvalidValue]);
    assert_eq!(report.diagnostics.first().unwrap().pointer, "/inputs/1/name");

    let filled = edit(
        &hidden,
        r#"{ "name": "to", "type": "address" }"#,
        r#"{ "name": "to", "type": "address", "default": "{inputs.from}" }"#,
    );
    assert!(publishers().compile_interface(&filled).is_ok());

    let optional = edit(
        &hidden,
        r#"{ "name": "to", "type": "address" }"#,
        r#"{ "name": "to", "type": "address", "optional": true }"#,
    );
    assert!(publishers().compile_interface(&optional).is_ok());
}

#[test]
fn an_input_can_state_that_it_has_no_effect() {
    let text = edit(TOKEN_TRANSFER, r#""optional": true }"#, r#""optional": true, "affects": false }"#);
    let compiled = publishers().compile_interface(&text).map(|compiled| compiled.bytes.clone()).unwrap();
    assert!(!Interface::parse(&compiled).unwrap().inputs().unwrap().get(4).unwrap().affects());
}

/// The renderer words each guarantee, so a postcondition has no `message` key.
#[test]
fn a_postcondition_states_no_message() {
    let worded = edit(
        TOKEN_TRANSFER,
        r#"{ "noOtherOutflows": { "from": "{inputs.from}" } }"#,
        r#"{ "noOtherOutflows": { "from": "{inputs.from}" }, "message": "nothing leaves {inputs.from}" }"#,
    );
    let report = publishers().compile_interface(&worded).map(|_| ()).unwrap_err();
    assert_eq!(report.codes(), [Code::UnknownKey]);
    assert_eq!(report.diagnostics.first().unwrap().pointer, "/postConditions/1/message");
}

#[test]
fn keywords_are_lowercase_words_other_than_the_verb() {
    let keywords = |words: &str| edit(TOKEN_TRANSFER, r#"["pay", "transfer"]"#, words);
    let compiled = publishers().compile_interface(TOKEN_TRANSFER).unwrap().bytes.clone();
    let interface = Interface::parse(&compiled).unwrap();
    let words: Vec<&[u8]> = interface.keyword_texts().unwrap().map(Result::unwrap).collect();
    assert_eq!(words, [&b"pay"[..], b"transfer"]);

    for refused in
        [r#"["send"]"#, r#"["Pay"]"#, r#"["pay", "pay"]"#, r#"["a", "b", "c", "d", "e", "f", "g", "h", "i"]"#]
    {
        let report = publishers().compile_interface(&keywords(refused)).map(|_| ()).unwrap_err();
        assert_eq!(report.codes(), [Code::InvalidValue], "{refused}");
    }
}

const STORED_INTENT_TREE: &str =
    include_str!("../../../../../definitions/solana.org/compiled/interfaces/multisig/storedIntent.json");
const APPROVE: &str = include_str!("../../../../../definitions/solana.org/compiled/interfaces/multisig/approve.json");

/// The stored `execute` of an `intent` output is a `bytes` output of a read.
#[test]
fn an_intent_output_takes_a_bytes_output_of_a_read() {
    let stated = edit(APPROVE, "{reads.stored.outputs.execute}", "{reads.stored.outputs.intent}");
    let paid = edit(
        APPROVE,
        r#""from": "{reads.stored.outputs.execute}""#,
        r#""from": "{reads.stored.outputs.execute}", "rentPayer": "{reads.stored.outputs.execute}""#,
    );

    for (read, vote, codes) in [
        (STORED_INTENT_TREE, APPROVE, Ok(())),
        (STORED_INTENT_TREE, stated.as_str(), Err(vec![Code::InvalidValue])),
        (STORED_INTENT_TREE, paid.as_str(), Err(vec![Code::UnknownKey])),
    ] {
        let mut catalog = publishers();
        catalog.compile_interface(read).unwrap();

        assert_eq!(catalog.compile_interface(vote).map(drop).map_err(|report| report.codes()), codes, "{vote}");
    }
}

/// A postcondition's amount can be a decimal, which the literals table holds. No other argument can.
#[test]
fn an_amount_can_be_a_literal() {
    let zero = edit(TOKEN_TRANSFER, r#""max": "{inputs.amount}""#, r#""max": "0""#);
    let compiled = compile_interface(&zero, &publishers()).unwrap();
    let interface = Interface::parse(&compiled.bytes).unwrap();
    let max = interface.post_conditions().unwrap()[0].decode().unwrap().amount().unwrap().literal().unwrap();

    assert_eq!(interface.literal_amount(max), Ok(0));

    let refused = [
        (r#""max": "{inputs.amount}""#, r#""max": "zero""#),
        (r#""from": "{inputs.from}", "mint""#, r#""from": "0", "mint""#),
    ];

    for (from, to) in refused {
        let report = compile_interface(&edit(TOKEN_TRANSFER, from, to), &publishers()).map(drop).unwrap_err();
        assert_eq!(report.codes(), [Code::InvalidValue], "{to}");
    }
}

/// An output can be absent. It is a number, a bool or a string, so that only an
/// optional segment of a message prints it.
#[test]
fn an_output_can_be_optional() {
    let outputs = r#""outputs": [{ "name": "expiresAt", "type": "u64", "optional": true }],"#;
    let newer = edit(TOKEN_TRANSFER, r#""outputs": [],"#, outputs);
    let compiled = publishers().compile_interface(&newer).map(|compiled| compiled.bytes.clone()).unwrap();
    let interface = Interface::parse(&compiled).unwrap();
    let output = *interface.outputs().unwrap().first().unwrap();
    assert!(output.optional() && output.value_type().unwrap().base == intents_spec::BaseType::U64);

    for absent in [r#""type": "bool""#, r#""type": "i64""#, r#""type": "string""#] {
        let text = edit(&newer, r#""type": "u64", "optional""#, &format!(r#"{absent}, "optional""#));
        assert!(publishers().compile_interface(&text).is_ok(), "{absent}");
    }
}

/// The spec parser refuses an optional output of another type, so the compiler names the output.
#[test]
fn an_optional_output_is_a_number_a_bool_or_a_string() {
    let outputs = r#""outputs": [{ "name": "expiresAt", "type": "u64", "optional": true }],"#;
    let newer = edit(TOKEN_TRANSFER, r#""outputs": [],"#, outputs);

    for refused in [r#""type": "address""#, r#""type": "mint""#, r#""type": "bytes""#, r#""type": { "array": "u64" }"#]
    {
        let text = edit(&newer, r#""type": "u64", "optional""#, &format!(r#"{refused}, "optional""#));
        let report = publishers().compile_interface(&text).map(drop).unwrap_err();

        assert_eq!(report.codes(), [Code::WrongType], "{refused}");
        assert_eq!(report.diagnostics[0].pointer, "/outputs/0/optional", "{refused}");
        assert!(report.diagnostics[0].message.starts_with("the output `expiresAt` cannot be optional"), "{refused}");
    }
}

#[test]
fn a_read_or_a_measured_output_is_not_optional() {
    let read =
        edit(QUOTE, r#"{ "name": "fee", "type": "u64" }"#, r#"{ "name": "fee", "type": "u64", "optional": true }"#);
    let report = publishers().compile_interface(&read).map(drop).unwrap_err();
    assert_eq!(report.codes(), [Code::InvalidValue]);
    assert_eq!(report.diagnostics[0].pointer, "/outputs");

    let measured = r#""measuredOutputs": [{ "name": "fee", "type": "u64", "optional": true }], "outputs": [],"#;
    let text = edit(TOKEN_TRANSFER, r#""outputs": [],"#, measured);
    let report = publishers().compile_interface(&text).map(drop).unwrap_err();
    assert_eq!(report.codes(), [Code::InvalidValue]);
    assert!(report.diagnostics[0].message.starts_with("the measured output `fee` cannot be optional"));
}

const SWAP_TREE: &str = include_str!("../../../../../definitions/solana.org/compiled/interfaces/token/swap.json");

/// `token.swap` with no rank.
fn swap() -> String {
    edit(&one_line(SWAP_TREE), r#""rank": "higher", "#, "")
}
const MIN_OUT_FROM: &str = r#""from": "{reads.quote.outputs.minOut}" }"#;

fn compile_swap(text: &str) -> Result<Vec<u8>, Vec<Code>> {
    let mut catalog = crate::test_support::with_reads(publishers());

    catalog.compile_interface(text).map(|compiled| compiled.bytes.clone()).map_err(|report| report.codes())
}

/// The input that a route's quote fills states the order in which a client ranks the routes.
#[test]
fn a_ranked_input_round_trips() {
    let ranked = edit(&swap(), MIN_OUT_FROM, r#""from": "{reads.quote.outputs.minOut}", "rank": "higher" }"#);
    let bytes = compile_swap(&ranked).unwrap();
    let interface = Interface::parse(&bytes).unwrap();
    let min_out = interface.inputs().unwrap().get(4).copied().unwrap();
    assert_eq!(min_out.rank(), Ok(Some(intents_spec::Rank::Higher)));

    let decompiled = crate::decompile_interface(&bytes, &crate::test_support::organizations());
    let text = serde_json::to_string(&decompiled.unwrap()).unwrap();
    assert_eq!(compile_swap(&text).unwrap(), bytes);
}

#[test]
fn a_rank_needs_a_u64_that_a_read_fills_and_one_rank_at_most() {
    let unknown = edit(&swap(), MIN_OUT_FROM, r#""from": "{reads.quote.outputs.minOut}", "rank": "best" }"#);
    assert!(compile_swap(&unknown).unwrap_err().contains(&Code::InvalidValue));

    let unfilled =
        edit(&swap(), r#""name": "amount", "type": "u64","#, r#""name": "amount", "type": "u64", "rank": "lower","#);
    assert_eq!(compile_swap(&unfilled).unwrap_err(), [Code::InvalidValue]);

    let mint = edit(&swap(), r#""name": "buy", "type": "mint","#, r#""name": "buy", "type": "mint", "rank": "lower","#);
    assert_eq!(compile_swap(&mint).unwrap_err(), [Code::InvalidValue]);
}

/// `minOut` bounds the inflow's `min`, so only `higher` ranks it.
#[test]
fn a_rank_agrees_with_the_postcondition_that_its_input_bounds() {
    let lower = edit(&swap(), MIN_OUT_FROM, r#""from": "{reads.quote.outputs.minOut}", "rank": "lower" }"#);
    let report = crate::test_support::with_reads(publishers()).compile_interface(&lower).unwrap_err();
    let finding = report.diagnostics.first().unwrap();
    assert_eq!(report.codes(), [Code::InvalidValue]);
    assert!(finding.message.contains("disagrees with the postcondition"), "{}", finding.message);

    let inflow = r#"{ "inflow": { "to": "{inputs.owner}", "mint": "{inputs.buy}", "min": "{inputs.minOut}" } }, "#;
    let unbound = edit(&one_line(SWAP_TREE), inflow, "");
    assert_eq!(compile_swap(&unbound).unwrap_err(), [Code::InvalidValue]);
}

/// An amount display can name its mint by address, such as SOL's.
#[test]
fn an_amount_display_names_a_mint_by_address() {
    let sol = r#""mint": "11111111111111111111111111111111" } }"#;
    let newer = edit(TOKEN_TRANSFER, r#""mint": "{inputs.mint}" } }"#, sol);
    let compiled = compile_interface(&newer, &publishers()).unwrap();
    let interface = Interface::parse(&compiled.bytes).unwrap();
    let amount = interface.inputs().unwrap().get(3).copied().unwrap();
    let mint = amount.amount_mint().unwrap();
    assert!(matches!(mint, intents_spec::ValueRef::Address(_)));
    assert_eq!(interface.amount_unit(mint), Ok(intents_spec::AmountUnit::Mint(mint)));

    let decompiled = crate::decompile_interface(&compiled.bytes, &crate::test_support::organizations());
    let text = serde_json::to_string(&decompiled.unwrap()).unwrap();
    assert!(text.contains(r#""mint":"11111111111111111111111111111111""#), "{text}");
    assert_eq!(compile_interface(&text, &publishers()).unwrap().bytes, compiled.bytes);

    let decimals = edit(&newer, sol, r#""decimals": "9" } }"#);
    assert!(compile_interface(&decimals, &publishers()).is_err());
}

/// A postcondition names a constant mint by its address, and only a `mint` takes an address.
#[test]
fn a_postcondition_names_a_mint_by_address() {
    let reference = r#""mint": "{inputs.mint}", "max""#;
    let sol = edit(TOKEN_TRANSFER, reference, r#""mint": "11111111111111111111111111111111", "max""#);
    let compiled = compile_interface(&sol, &publishers()).unwrap();
    let interface = Interface::parse(&compiled.bytes).unwrap();
    let mint = interface.post_conditions().unwrap().first().unwrap().decode().unwrap().addresses().nth(1).unwrap();
    let intents_spec::ValueRef::Address(mint) = mint else { panic!("an address") };
    assert_eq!(interface.addresses().unwrap().get(usize::from(mint)), Some(&intents_spec::Address([0; 32])));

    let organizations = crate::test_support::organizations();
    let text = serde_json::to_string(&crate::decompile_interface(&compiled.bytes, &organizations).unwrap()).unwrap();
    assert_eq!(compile_interface(&text, &publishers()).unwrap().bytes, compiled.bytes);

    let literal_from = edit(
        TOKEN_TRANSFER,
        r#""from": "{inputs.from}", "mint""#,
        r#""from": "11111111111111111111111111111111", "mint""#,
    );
    let refused = compile_interface(&literal_from, &publishers()).map(|_| ()).unwrap_err();
    assert_eq!(refused.codes(), [Code::InvalidValue]);
}

#[test]
fn the_ux_metadata_is_not_part_of_the_document() {
    let annotated = edit(
        TOKEN_TRANSFER,
        r#""display": "Send"#,
        r#""examples": [{ "inputs": { "amount": "1" }, "sentence": "Send 1" }], "unranked": "one route", "baseUnits": { "amount": "fixed" }, "display": "Send"#,
    );
    let plain = compile_interface(TOKEN_TRANSFER, &publishers()).unwrap().bytes;

    assert_eq!(compile_interface(&annotated, &publishers()).unwrap().bytes, plain);
}
