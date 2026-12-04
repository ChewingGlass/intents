use super::*;
use crate::diagnostic::Code;
use crate::test_support::{edit, publishers, TOKEN_TRANSFER};
use sdp_intents_spec::Interface;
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
    let text = edit(TOKEN_TRANSFER, r#"{ "noOtherOutflows": { "from": "{inputs.from}" },"#, r#"{ "invokesOnly": [],"#);
    let report = compile_interface(&text, &publishers()).unwrap_err();

    assert_eq!(report.codes(), [Code::InvalidValue]);
}

const QUOTE: &str = r#"{
  "spec": "sdp-intents@1.5", "kind": "interface", "id": "chewing.glass/token.transfer.quote", "version": "1.0.0",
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
    let text = edit(TOKEN_TRANSFER, r#""spec": "sdp-intents@1.4""#, r#""spec": "sdp-intents@1.5""#);
    let text = edit(
        &text,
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
        interface.input_source(4),
        Ok(Some(sdp_intents_spec::InputSource::Default(sdp_intents_spec::ValueRef {
            source: sdp_intents_spec::ValueSource::Literal,
            ..
        })))
    ));
    assert_eq!(interface.input_source(0), Ok(None));
}

#[test]
fn a_read_input_default_compiles_in_the_read_interface() {
    let compiled = publishers().compile_interface(QUOTE).map(|compiled| compiled.bytes.clone()).unwrap();
    let interface = Interface::parse(&compiled).unwrap();

    assert!(interface.is_read());
    assert!(interface.input_source(2).unwrap().is_some());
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
    let text = edit(&sourced_transfer(), "chewing.glass/token.transfer.quote@^1", "chewing.glass/token.transfer@^1");
    let text = edit(&text, r#""inputs": { "mint": "{inputs.mint}", "amount": "{inputs.amount}" }"#, r#""inputs": {}"#);
    let report = catalog
        .compile_interface(&text.replace(r#""version": "1.0.0""#, r#""version": "1.1.0""#))
        .map(|_| ())
        .unwrap_err();

    assert_eq!(report.codes(), [Code::InvalidValue]);
}

#[test]
fn a_minor_version_can_add_input_sources() {
    let earlier = publishers().compile_interface(TOKEN_TRANSFER).unwrap().bytes.clone();
    let later_text = sourced_transfer().replace(r#""version": "1.0.0""#, r#""version": "1.1.0""#);
    let later = quote_catalog().compile_interface(&later_text).unwrap().bytes.clone();

    assert_eq!(
        sdp_intents_spec::check_minor_successor(
            &Interface::parse(&earlier).unwrap(),
            &Interface::parse(&later).unwrap()
        ),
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
    let filled = edit(&filled, r#""spec": "sdp-intents@1.4""#, r#""spec": "sdp-intents@1.5""#);
    assert!(publishers().compile_interface(&filled).is_ok());

    let optional = edit(
        &hidden,
        r#"{ "name": "to", "type": "address" }"#,
        r#"{ "name": "to", "type": "address", "optional": true }"#,
    );
    assert!(publishers().compile_interface(&optional).is_ok());
}

#[test]
fn an_input_without_effect_states_spec_1_5() {
    let text = edit(TOKEN_TRANSFER, r#""optional": true }"#, r#""optional": true, "affects": false }"#);
    let report = publishers().compile_interface(&text).map(|_| ()).unwrap_err();
    assert_eq!(report.codes(), [Code::InvalidValue]);

    let text = edit(&text, r#""spec": "sdp-intents@1.4""#, r#""spec": "sdp-intents@1.5""#);
    let compiled = publishers().compile_interface(&text).map(|compiled| compiled.bytes.clone()).unwrap();
    assert!(!Interface::parse(&compiled).unwrap().inputs().unwrap().get(4).unwrap().affects());
}
