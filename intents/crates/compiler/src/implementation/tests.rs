use sdp_intents_spec::{AddressSource, Encoding, Implementation, RecipeKind, Segment, ValueRef, ValueSource};

use super::compile_implementation;
use crate::diagnostic::Code;
use crate::test_support::{
    catalog, edit, publishers, SPL_TOKEN_TRANSFER, SYSTEM_TRANSFER, TOKEN_2022_TRANSFER, TOKEN_TRANSFER,
};

#[test]
fn a_name_is_a_derived_address_with_a_label_of_inputs() {
    let named = |names: &str| {
        let text = format!("{}, \"names\": {names} }}", SYSTEM_TRANSFER.trim_end().trim_end_matches('}'));

        compile_implementation(&text, &catalog())
    };

    let compiled = named(r#"[{ "address": "{accounts.to}", "label": "the recipient {inputs.to}" }]"#).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let [name] = implementation.names().unwrap() else { panic!("one name") };

    assert_eq!(implementation.text(name.label).unwrap(), b"the recipient {i1}");
    assert_eq!(name.address(), Ok(AddressSource::Value(ValueRef { source: ValueSource::Account, index: 1 })));

    let literal = named(r#"[{ "address": "11111111111111111111111111111111", "label": "system" }]"#);
    assert!(literal.unwrap_err().codes().contains(&Code::InvalidValue));

    let account = named(r#"[{ "address": "{accounts.to}", "label": "{accounts.to}" }]"#);
    assert!(account.is_err());
}

/// Each instruction in the JSON is one instruction of the document, or the compile fails.
/// Before the writer failed on a count that did not fit, an instruction past 255 instruction
/// accounts was dropped, and so was every instruction after it.
#[test]
fn an_instruction_that_does_not_fit_fails_the_compile() {
    let instruction = r#"{
            "program": "11111111111111111111111111111111",
            "accounts": ["from", "to"],
            "data": [{ "value": "02000000", "encoding": "hex" }, { "value": "{inputs.amount}", "encoding": "u64le" }]
          }"#;
    let wide = instruction.replace(r#"["from", "to"]"#, &format!("[{}]", vec![r#""from""#; 256].join(", ")));
    let instructions = [instruction, &wide, instruction, instruction].join(", ");
    let text = SYSTEM_TRANSFER.replacen(
        SYSTEM_TRANSFER
            .get(SYSTEM_TRANSFER.find(r#""instructions": ["#).unwrap()..SYSTEM_TRANSFER.find("]\n  },").unwrap())
            .unwrap(),
        &format!(r#""instructions": [{instructions}"#),
        1,
    );

    let report = compile_implementation(&text, &catalog()).unwrap_err();

    assert!(report.codes().iter().all(|code| *code == Code::LimitExceeded), "{:?}", report.codes());
    assert!(!report.codes().is_empty());
}

/// A writable account that an input names can receive value, so the signer reads the input in
/// the message, an `applies` pin, or a postcondition. Before, a recipe could send value to an
/// address that no text showed.
#[test]
fn a_writable_input_that_no_text_shows_is_refused() {
    let silent = edit(SYSTEM_TRANSFER, "SOL from {inputs.from} to {inputs.to}", "SOL from {inputs.from}");
    // Spec 1.0 holds no postcondition and no applies message.
    let no_guarantee = |text: &str| {
        let mut document: serde_json::Value = serde_json::from_str(text).unwrap();
        let object = document.as_object_mut().unwrap();
        object.remove("postConditions");
        object["spec"] = "sdp-intents@1.0".into();
        object["applies"].as_array_mut().unwrap().iter_mut().for_each(|check| {
            check.as_object_mut().unwrap().remove("message");
        });

        document.to_string()
    };

    assert_eq!(compile_implementation(&silent, &catalog()).unwrap_err().codes(), [Code::UnprintedInput]);
    assert!(compile_implementation(&no_guarantee(SYSTEM_TRANSFER), &catalog()).is_ok());
    assert_eq!(
        compile_implementation(&no_guarantee(&silent), &catalog()).unwrap_err().codes(),
        [Code::UnprintedWritableInput, Code::UnprintedInput]
    );
}

#[test]
fn compiles_the_system_transfer() {
    let compiled = compile_implementation(SYSTEM_TRANSFER, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let instruction = implementation.instructions().unwrap().first().unwrap();

    assert_eq!(implementation.recipe(), Ok(RecipeKind::Static));
    assert_eq!(implementation.applies().unwrap().len(), 2);
    assert_eq!(implementation.accounts().unwrap().len(), 3);
    assert_eq!(implementation.instruction_accounts(instruction).unwrap(), &[0, 1]);
    assert_eq!(implementation.message().unwrap().as_bytes(), b"transfer {i3} SOL from {i0} to {i1}");
}

/// A remote transfer with a pinned account, which the interface has no output to bind.
const REMOTE_TRANSFER: &str = r#"{
      "spec": "sdp-intents@1.0", "kind": "implementation", "id": "chewing.glass/remote-transfer", "version": "1.0.0",
      "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d", "implements": "chewing.glass/token.transfer@^1",
      "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to}; memo {inputs.memo}",
      "recipe": { "kind": "remote", "url": "https://example.invalid", "returns": "instructions",
                  "accounts": [{ "name": "wallet", "address": "11111111111111111111111111111112" }] },
      "postConditions": [{ "invokesOnly": ["11111111111111111111111111111111"], "message": "only System instructions run" }]
    }"#;

#[test]
fn compiles_a_remote_recipe_with_pinned_accounts() {
    let compiled = compile_implementation(REMOTE_TRANSFER, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();

    assert_eq!(implementation.recipe(), Ok(RecipeKind::Remote));
    assert_eq!(implementation.url().unwrap(), b"https://example.invalid");
    assert_eq!(implementation.accounts().unwrap().len(), 1);
}

#[test]
fn a_remote_recipe_states_invokes_only_and_what_it_returns() {
    let no_invokes_only = REMOTE_TRANSFER.replace(
        r#""invokesOnly": ["11111111111111111111111111111111"]"#,
        r#""outflow": { "from": "{inputs.from}", "mint": "{inputs.mint}", "max": "{inputs.amount}" }"#,
    );

    let unknown_returns = REMOTE_TRANSFER.replace(r#""returns": "instructions""#, r#""returns": "quotes""#);
    let codes = |text: &str| compile_implementation(text, &catalog()).err().map(|report| report.codes());

    assert_eq!(codes(&no_invokes_only), Some(vec![Code::MissingKey]));
    assert_eq!(codes(&unknown_returns), Some(vec![Code::InvalidValue]));
    assert_eq!(
        compile_implementation(
            &REMOTE_TRANSFER.replace(r#""returns": "instructions""#, r#""returns": "transaction""#),
            &catalog()
        )
        .map(|compiled| Implementation::parse(&compiled.bytes).and_then(|implementation| implementation.recipe()).ok()),
        Ok(Some(RecipeKind::RemoteTransaction))
    );
}

#[test]
fn compiles_the_spl_token_transfer() {
    let compiled = compile_implementation(SPL_TOKEN_TRANSFER, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let instructions = implementation.instructions().unwrap();
    let transfer_data = implementation.instruction_segments(&instructions[1]).unwrap();

    assert_eq!(instructions.len(), 2);
    assert!(matches!(implementation.accounts().unwrap().get(6).unwrap().address(), Ok(AddressSource::Ata { .. })));
    assert_eq!(transfer_data[2].decode(), Ok(Segment::AccountBytes { account: 3, owner: 0, offset: 44, length: 1 }));
}

#[test]
fn compiles_the_token_2022_builder_call() {
    let compiled = compile_implementation(TOKEN_2022_TRANSFER, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let call = implementation.instructions().unwrap().first().unwrap();

    assert_eq!(implementation.recipe(), Ok(RecipeKind::Program));
    assert_eq!(implementation.instruction_accounts(call).unwrap(), &[0, 1, 2, 3, 4]);
    assert_eq!(implementation.instruction_segments(call).unwrap().len(), 4);
    assert_eq!(implementation.post_conditions().unwrap().len(), 2);
}

/// A builder call can pass the builder's bumps, in borsh. No other place can name them.
#[test]
fn only_a_builder_call_names_the_bumps() {
    let compiled = compile_implementation(TOKEN_2022_TRANSFER, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let call = implementation.instructions().unwrap().first().unwrap();
    let last = implementation.instruction_segments(call).unwrap().last().unwrap().decode().unwrap();
    let static_bumps = edit(
        SYSTEM_TRANSFER,
        r#"{ "value": "{inputs.amount}", "encoding": "u64le" }"#,
        r#"{ "value": "{inputs.amount}", "encoding": "u64le" }, { "value": "{builder.bumps}", "encoding": "borsh" }"#,
    );

    assert_eq!(
        last,
        Segment::Reference { value: ValueRef { source: ValueSource::Bumps, index: 0 }, encoding: Encoding::Borsh }
    );

    assert_eq!(compile_implementation(&static_bumps, &catalog()).unwrap_err().codes(), [Code::ReferenceNotAllowed]);
}

#[test]
fn names_the_input_that_a_typo_meant() {
    let text = edit(SYSTEM_TRANSFER, r#""{inputs.amount}", "encoding""#, r#""{inputs.amout}", "encoding""#);
    let report = compile_implementation(&text, &catalog()).unwrap_err();
    let rendered = report.render("system-transfer/1.0.0.json", &text);

    assert_eq!(report.codes(), [Code::UnknownReference]);
    assert!(rendered.contains("--> system-transfer/1.0.0.json:25:22"), "{rendered}");
    assert!(rendered.contains("did you mean `{inputs.amount}`?"), "{rendered}");
}

const SYSTEM_PROGRAM_OWNER: &str = r#""owner": "11111111111111111111111111111111""#;

fn with_account_bytes_address(key: &str) -> String {
    edit(
        SYSTEM_TRANSFER,
        r#""address": "{inputs.to}""#,
        &format!(
            r#""address": {{ "{key}": {{ "account": "{{accounts.from}}", {SYSTEM_PROGRAM_OWNER}, "offset": "8" }} }}"#
        ),
    )
}

#[test]
fn reads_an_address_from_account_bytes() {
    assert!(compile_implementation(&with_account_bytes_address("read"), &catalog()).is_ok());
}

#[test]
fn names_the_new_key_of_an_old_account_bytes_address() {
    let report = compile_implementation(&with_account_bytes_address("hasOne"), &catalog()).unwrap_err();
    let [diagnostic] = report.diagnostics.as_slice() else { panic!("{:?}", report.diagnostics) };

    assert_eq!(diagnostic.code, Code::UnknownKey);
    assert_eq!(diagnostic.pointer, "/recipe/accounts/1/address/hasOne");
    assert_eq!(diagnostic.message, "the address source `hasOne` is now `read`");
    assert_eq!(
        diagnostic.help.as_deref(),
        Some("rename `hasOne` to `read`. The fields `account`, `owner`, and `offset` stay.")
    );
}

#[test]
fn names_the_encoding_that_fits() {
    let text = edit(SYSTEM_TRANSFER, r#""encoding": "u64le""#, r#""encoding": "u32le""#);
    let report = compile_implementation(&text, &catalog()).unwrap_err();
    let diagnostic = report.diagnostics.first().unwrap();

    assert_eq!(diagnostic.code, Code::EncodingMismatch);
    assert_eq!(diagnostic.pointer, "/recipe/instructions/0/data/1/encoding");
    assert_eq!(diagnostic.help.as_deref(), Some("use `u64le`"));
}

#[test]
fn a_builder_account_is_readonly_and_never_a_payer() {
    let writable = edit(
        TOKEN_2022_TRANSFER,
        r#"{ "name": "mint", "address": "{inputs.mint}" }"#,
        r#"{ "name": "mint", "address": "{inputs.mint}", "writable": true }"#,
    );

    let payer = edit(TOKEN_2022_TRANSFER, r#""address": "{inputs.to}""#, r#""address": "{payers.rent}""#);

    assert_eq!(compile_implementation(&writable, &catalog()).unwrap_err().codes(), [Code::BuilderAccountWritable]);
    assert_eq!(compile_implementation(&payer, &catalog()).unwrap_err().codes(), [Code::BuilderAccountPayer]);
}

#[test]
fn only_one_builder_account_pays_for_the_stated_intent() {
    let older = |text: &str| edit(text, r#""spec": "sdp-intents@1.12""#, r#""spec": "sdp-intents@1.0""#);
    let account = r#"{ "name": "mint", "address": "{inputs.mint}" }"#;
    let payer = r#"{ "name": "mint", "address": "{inputs.mint}", "statedPayer": true }"#;
    let one = edit(TOKEN_2022_TRANSFER, account, payer);
    let two = edit(&one, r#""address": "{inputs.to}""#, r#""address": "{inputs.to}", "statedPayer": true"#);
    let static_payer = edit(SYSTEM_TRANSFER, r#""writable": true, "signer": true"#, r#""statedPayer": true"#);

    assert!(compile_implementation(&one, &catalog()).is_ok());
    assert!(compile_implementation(&older(&one), &catalog()).unwrap_err().codes().contains(&Code::InvalidValue));
    assert_eq!(compile_implementation(&two, &catalog()).unwrap_err().codes(), [Code::StatedPayer]);
    assert_eq!(compile_implementation(&static_payer, &catalog()).unwrap_err().codes(), [Code::StatedPayer]);
}

#[test]
fn reports_every_finding_in_one_pass() {
    let text = edit(
        SPL_TOKEN_TRANSFER,
        r#""accounts": ["source", "mint", "destination", "from"]"#,
        r#""accounts": ["sorce", "mint", "destination", "from"]"#,
    );

    let text = edit(&text, r#""message": "transfer"#, r#""mesage": "transfer"#);
    let report = compile_implementation(&text, &catalog()).unwrap_err();

    assert!(report.codes().contains(&Code::UnknownReference));
    assert!(report.codes().contains(&Code::UnknownKey));
    assert!(report.codes().contains(&Code::MissingKey));
}

#[test]
fn names_the_interfaces_that_exist() {
    let text = edit(SYSTEM_TRANSFER, "chewing.glass/token.transfer@^1", "chewing.glass/token.send@^1");
    let report = compile_implementation(&text, &catalog()).unwrap_err();

    assert_eq!(report.codes(), [Code::UnknownInterface]);
    assert_eq!(
        report.diagnostics.first().unwrap().help.as_deref(),
        Some("the defined interfaces are `chewing.glass/token.transfer`")
    );
}

#[test]
fn an_interface_that_failed_is_not_unknown() {
    let mut catalog = publishers();
    catalog.add_failed_interface("chewing.glass/token.transfer");

    let report = compile_implementation(SYSTEM_TRANSFER, &catalog).unwrap_err();

    assert_eq!(report.codes(), [Code::InterfaceFailed]);
}

#[test]
fn a_syntax_error_keeps_its_line() {
    let text = edit(SYSTEM_TRANSFER, r#""version": "1.0.3","#, r#""version": "1.0.3""#);
    let report = compile_implementation(&text, &catalog()).unwrap_err();

    assert_eq!(report.syntax.as_ref().map(|syntax| syntax.line), Some(6));
}

/// The message is the signed text, so it prints each input that can change the transaction, unless
/// the interface states that it changes nothing. A postcondition that names an input does not show
/// it, because a fully checked text states no guarantees.
#[test]
fn the_message_prints_each_input_that_affects_the_transaction() {
    let unprinted = REMOTE_TRANSFER.replace("; memo {inputs.memo}", "");
    let codes = compile_implementation(&unprinted, &catalog()).err().map(|report| report.codes());
    assert_eq!(codes, Some(vec![Code::UnprintedInput]));

    let mut inert = publishers();
    let interface = edit(TOKEN_TRANSFER, r#""optional": true }"#, r#""optional": true, "affects": false }"#);
    inert.compile_interface(&interface).unwrap();
    assert!(compile_implementation(&unprinted, &inert).is_ok());

    let named = SYSTEM_TRANSFER.replace(" to {inputs.to}", "");
    let codes = compile_implementation(&named, &catalog()).err().map(|report| report.codes());
    assert_eq!(codes, Some(vec![Code::UnprintedInput]), "the implementation's inflow names `to`");
}

/// Each value of the message ends where a reader can see it end, so no two intents print one text.
#[test]
fn a_message_whose_values_can_run_together_is_refused() {
    let ambiguous = |message: &str| {
        let text = SYSTEM_TRANSFER.replace("transfer {inputs.amount} SOL from {inputs.from} to {inputs.to}", message);
        compile_implementation(&text, &catalog()).err().map(|report| report.codes())
    };

    assert_eq!(ambiguous("transfer {inputs.amount} SOL from {inputs.from} to {inputs.to}"), None);
    assert_eq!(ambiguous("transfer {inputs.amount}{inputs.from} to {inputs.to}"), Some(vec![Code::AmbiguousTemplate]));
    assert_eq!(
        ambiguous("transfer {inputs.amount}.0 SOL from {inputs.from} to {inputs.to}"),
        Some(vec![Code::AmbiguousTemplate])
    );
    assert_eq!(
        ambiguous("transfer {inputs.amount} SOL from {inputs.from} to {inputs.to} (bob)"),
        Some(vec![Code::AmbiguousTemplate])
    );
}

#[test]
fn the_message_prints_a_variable_economic_limit() {
    let source = SYSTEM_TRANSFER.replace("transfer {inputs.amount}", "transfer");
    let report = compile_implementation(&source, &catalog()).unwrap_err();

    assert_eq!(report.codes(), [Code::UnprintedInput]);
}

/// The system transfer with `fields` after its last key, at spec `spec`.
fn declared(spec: &str, fields: &str) -> Result<crate::CompiledImplementation, crate::diagnostic::Report> {
    let text = format!("{}, {fields} }}", SYSTEM_TRANSFER.trim_end().trim_end_matches('}'));
    let text = text.replacen(r#""spec": "sdp-intents@1.8""#, &format!(r#""spec": "{spec}""#), 1);

    compile_implementation(&text, &catalog())
}

/// A funder slot names a program by address or account, a data prefix, and an account index, and
/// the declarations need spec 1.9.
#[test]
fn compiles_a_funder_slot_and_an_account_kind() {
    let fields = r#""funderSlots": [{ "program": "{accounts.to}", "dataPrefix": "02000000", "account": "1" }],
      "accountKinds": [{ "name": "test vault", "owner": "11111111111111111111111111111111", "discriminator": "aa",
                         "dataLength": "41", "authorities": [{ "offset": "9", "tag": "01" }] }]"#;
    let compiled = declared("sdp-intents@1.9", fields).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let [slot] = implementation.funder_slots().unwrap() else { panic!("one slot") };
    let [kind] = implementation.account_kinds().unwrap() else { panic!("one kind") };
    let [authority] = implementation.kind_authorities(kind).unwrap() else { panic!("one authority") };

    assert_eq!(implementation.text(slot.data_prefix).unwrap(), [2, 0, 0, 0]);
    assert_eq!(slot.account, 1);
    assert_eq!(ValueRef::try_from(slot.program).unwrap().source, ValueSource::Account);
    assert_eq!(implementation.text(kind.name).unwrap(), b"test vault");
    assert_eq!((kind.data_len.get(), authority.offset.get()), (41, 9));
    assert_eq!(implementation.text(authority.tag).unwrap(), [1]);

    let stated_1_8 = declared("sdp-intents@1.8", fields).unwrap_err();
    assert_eq!(stated_1_8.codes(), [Code::InvalidValue]);
}

/// A slot's prefund bounds what its instruction puts above the rent-exempt minimums. A slot with no
/// prefund holds zero.
#[test]
fn compiles_a_funder_slot_s_prefund() {
    let slot =
        |prefund: &str| format!(r#""funderSlots": [{{ "program": "{{accounts.to}}", "account": "1"{prefund} }}]"#);
    let prefund_of = |fields: &str| {
        let compiled = declared("sdp-intents@1.9", fields).unwrap();
        let implementation = Implementation::parse(&compiled.bytes).unwrap();
        let [slot] = implementation.funder_slots().unwrap() else { panic!("one slot") };

        slot.prefund_lamports.get()
    };

    assert_eq!(prefund_of(&slot(r#", "prefund": { "maxLamports": "3953280" }"#)), 3_953_280);
    assert_eq!(prefund_of(&slot("")), 0);

    let number = declared("sdp-intents@1.9", &slot(r#", "prefund": { "maxLamports": 5 }"#)).unwrap_err();
    assert!(number.codes().contains(&Code::WrongType), "{:?}", number.codes());
}

#[test]
fn refuses_a_slot_program_that_is_an_input_and_a_kind_with_no_authority() {
    let input = r#""funderSlots": [{ "program": "{inputs.to}", "account": "0" }]"#;
    let no_authority =
        r#""accountKinds": [{ "name": "vault", "owner": "11111111111111111111111111111111", "authorities": [] }]"#;
    let long_tag = r#""accountKinds": [{ "name": "vault", "owner": "11111111111111111111111111111111",
                                        "authorities": [{ "offset": "8", "tag": "0102030405" }] }]"#;
    let tag_before_start = r#""accountKinds": [{ "name": "vault", "owner": "11111111111111111111111111111111",
                                               "authorities": [{ "offset": "0", "tag": "01" }] }]"#;

    assert!(declared("sdp-intents@1.9", input).unwrap_err().codes().contains(&Code::InvalidValue));
    assert!(declared("sdp-intents@1.9", no_authority).unwrap_err().codes().contains(&Code::MissingKey));
    assert!(declared("sdp-intents@1.9", long_tag).unwrap_err().codes().contains(&Code::LimitExceeded));
    assert!(declared("sdp-intents@1.9", tag_before_start).unwrap_err().codes().contains(&Code::InvalidValue));
}

/// `setsAuthority` names an account kind of the implementation, so it needs spec 1.9.
#[test]
fn sets_authority_needs_spec_1_9() {
    let sets = r#"{ "setsAuthority": { "account": "{inputs.to}", "to": "{inputs.from}" } }"#;
    let text = |spec: &str| {
        let text = SYSTEM_TRANSFER.replacen(r#""postConditions": ["#, &format!(r#""postConditions": [{sets}, "#), 1);

        compile_implementation(&text.replacen(r#""spec": "sdp-intents@1.8""#, spec, 1), &catalog())
    };

    assert!(text(r#""spec": "sdp-intents@1.9""#).is_ok());
    assert!(text(r#""spec": "sdp-intents@1.8""#).is_err());
}

/// Spec 1.10: only an implementation of an interface with an `intent` input, whose recipe names a
/// stated payer, declares stated signers.
#[test]
fn stated_signers_need_a_stated_intent_and_a_stated_payer() {
    let signers = r#""statedSigners": { "pda": { "program": "11111111111111111111111111111111",
        "seeds": [{ "value": "seed", "encoding": "utf8" }] }, "first": "1" } }"#;
    let text = format!("{}, {signers}", SYSTEM_TRANSFER.trim_end().trim_end_matches('}'));
    let report = compile_implementation(&text, &catalog()).unwrap_err();

    assert_eq!(report.codes(), [Code::InvalidValue]);
    assert!(report.render("transfer.json", &text).contains("states no `intent` input"));
}

/// An owner hint can name an account of the recipe, which resolves after the recipe declares it.
#[test]
fn an_owner_hint_names_an_account_of_the_recipe() {
    let named = |account: &str| {
        let text = edit(SPL_TOKEN_TRANSFER, r#""account": "{inputs.mint}""#, &format!(r#""account": "{account}""#));

        compile_implementation(&text, &catalog())
    };

    let compiled = named("{accounts.source}").unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let [hint, _] = implementation.applies().unwrap() else { panic!("two hints") };
    let source = implementation.accounts().unwrap().iter().position(|account| {
        account.address().is_ok_and(|address| matches!(address, sdp_intents_spec::AddressSource::Ata { .. }))
    });

    assert_eq!(ValueRef::try_from(hint.value).unwrap().source, ValueSource::Account);
    assert_eq!(Some(usize::from(ValueRef::try_from(hint.value).unwrap().index)), source);
    assert!(named("{accounts.nothing}").is_err());
}

/// A hint takes a Token-2022 extension by its name, and needs spec 1.12.
#[test]
fn an_owner_hint_names_a_token_2022_extension() {
    let hint = r#""withoutExtension": "transferFeeConfig""#;
    let with = |text: &str| edit(TOKEN_2022_TRANSFER, hint, text);

    let compiled = compile_implementation(TOKEN_2022_TRANSFER, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let [check] = implementation.applies().unwrap() else { panic!("one hint") };
    assert_eq!(sdp_intents_spec::AppliesKind::try_from(check.kind), Ok(sdp_intents_spec::AppliesKind::LacksExtension));
    assert_eq!(check.extension(), 1);

    let has = compile_implementation(&with(r#""extension": "transferFeeConfig""#), &catalog()).unwrap();
    let [check] = Implementation::parse(&has.bytes).unwrap().applies().unwrap() else { panic!("one hint") };
    assert_eq!(sdp_intents_spec::AppliesKind::try_from(check.kind), Ok(sdp_intents_spec::AppliesKind::HasExtension));

    for text in [
        r#""extension": "transferFees""#,
        r#""extension": "transferFeeConfig", "withoutExtension": "transferHook""#,
        r#""extension": "transferFeeConfig", "discriminator": "01""#,
    ] {
        let codes = compile_implementation(&with(text), &catalog()).unwrap_err().codes();
        assert!(codes.contains(&Code::InvalidValue), "{text}: {codes:?}");
    }

    let older = edit(TOKEN_2022_TRANSFER, r#""spec": "sdp-intents@1.12""#, r#""spec": "sdp-intents@1.8""#);
    assert_eq!(compile_implementation(&older, &catalog()).unwrap_err().codes(), [Code::InvalidValue]);
}

/// From spec 1.14 an owner hint can compare a set `COption` address of the account with an input.
#[test]
fn an_option_hint_compiles_and_decompiles_to_its_bytes() {
    let owner = "\"owner\": \"TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA\",\n      \"message\"";
    let hinted = "\"owner\": \"TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA\", \"offset\": \"0\", \"optionEquals\": \"{inputs.to}\",\n      \"message\"";
    let older = edit(SPL_TOKEN_TRANSFER, owner, hinted);
    assert!(compile_implementation(&older, &catalog()).unwrap_err().codes().contains(&Code::InvalidValue));

    let text = edit(&older, "sdp-intents@1.8", "sdp-intents@1.14");
    let compiled = compile_implementation(&text, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let check = implementation.applies().unwrap().first().unwrap().option_equals().unwrap();
    assert_eq!(
        check,
        sdp_intents_spec::OptionEquals { offset: 0, input: ValueRef { source: ValueSource::Input, index: 1 } }
    );

    let interface = catalog().compile_interface(TOKEN_TRANSFER).unwrap().bytes.clone();
    let organizations = crate::Organizations::from([(crate::test_support::SOLANA_ORG, "chewing.glass".to_owned())]);
    let json = crate::decompile_implementation(&compiled.bytes, &interface, &organizations).unwrap();
    assert_eq!(json["applies"][0]["optionEquals"], "{inputs.to}");
    assert_eq!(compile_implementation(&json.to_string(), &catalog()).unwrap().bytes, compiled.bytes);

    let amount = edit(&text, "\"optionEquals\": \"{inputs.to}\"", "\"optionEquals\": \"{inputs.amount}\"");
    assert!(compile_implementation(&amount, &catalog()).is_err());
}
