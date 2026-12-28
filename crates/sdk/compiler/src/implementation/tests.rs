use intents_spec::{AddressSource, Encoding, Implementation, Index, NameAddress, RecipeKind, Runs, Segment, ValueRef};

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
    assert_eq!(name.address(), Ok(NameAddress::value(ValueRef::Account(Index::new(1)))));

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
    let pointers: Vec<&str> = report.diagnostics.iter().map(|finding| finding.pointer.as_str()).collect();
    assert_eq!(pointers, ["/recipe/instructions/1", "/recipe/instructions/2", "/recipe/instructions/3"]);
}

/// The spec's check of the written document reports a table over its limit, such as 13 instructions.
#[test]
fn a_table_over_its_limit_fails_the_compile() {
    let start = SYSTEM_TRANSFER.find(r#""instructions": ["#).unwrap();
    let end = SYSTEM_TRANSFER.find("]\n  },").unwrap();
    let instruction = SYSTEM_TRANSFER.get(start + r#""instructions": ["#.len()..end).unwrap();
    let text = SYSTEM_TRANSFER.replacen(instruction, &vec![instruction; 13].join(", "), 1);

    let report = compile_implementation(&text, &catalog()).unwrap_err();

    assert_eq!(report.codes(), [Code::LimitExceeded]);
    assert_eq!(report.diagnostics[0].message, "13 instructions, and the limit is 12");
}

/// A writable account that an input names can receive value, so the signer reads the input in
/// the message, an `applies` pin, or a postcondition. Before, a recipe could send value to an
/// address that no text showed.
#[test]
fn a_writable_input_that_no_text_shows_is_refused() {
    let silent = edit(SYSTEM_TRANSFER, "SOL from {inputs.from} to {inputs.to}", "SOL from {inputs.from}");
    let no_guarantee = |text: &str| {
        let mut document: serde_json::Value = serde_json::from_str(text).unwrap();
        let object = document.as_object_mut().unwrap();
        object.remove("postConditions");
        object["spec"] = "intents@1".into();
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
    assert_eq!(implementation.applies_checks().unwrap().len(), 2);
    assert_eq!(implementation.accounts().unwrap().len(), 3);
    assert_eq!(implementation.instruction_accounts(instruction).unwrap(), &[Index::new(0), Index::new(1)]);
    assert_eq!(implementation.message().unwrap().as_bytes(), b"transfer {i3} SOL from {i0} to {i1}");
}

/// A remote transfer with a pinned account, which the interface has no output to bind.
const REMOTE_TRANSFER: &str = r#"{
      "spec": "intents@1", "kind": "implementation", "id": "chewing.glass/remote-transfer", "version": "1.0.0",
      "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d", "implements": "chewing.glass/token.transfer@^1",
      "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to}; memo {inputs.memo}",
      "recipe": { "kind": "remote", "url": "https://example.invalid", "returns": "instructions",
                  "accounts": [{ "name": "wallet", "address": "11111111111111111111111111111112" }] },
      "postConditions": [{ "invokesOnly": ["11111111111111111111111111111111"] }]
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
    let account = |position: u8| ValueRef::Account(Index::new(position));
    let destination = AddressSource::Ata { owner: account(1), mint: account(2), token_program: account(4) };

    assert_eq!(implementation.accounts().unwrap().get(6).unwrap().address(), Ok(destination));
    assert_eq!(transfer_data[2].decode(), Ok(Segment::account_bytes(Index::new(2), Index::new(0), 44, 1)));
}

/// The derived accounts go last, so moving one among the others changes no address.
#[test]
fn a_derived_account_comes_last_and_reads_earlier_accounts() {
    let addresses = |source: &str| {
        let compiled = compile_implementation(source, &catalog()).unwrap();
        let accounts = Implementation::parse(&compiled.bytes).unwrap().accounts().unwrap().to_vec();

        accounts.iter().map(|account| account.address().unwrap()).collect::<Vec<_>>()
    };
    let mut source: serde_json::Value = serde_json::from_str(SPL_TOKEN_TRANSFER).unwrap();
    let accounts = source["recipe"]["accounts"].as_array_mut().unwrap();
    let destination = accounts.remove(1);
    accounts.insert(2, destination);

    assert_eq!(addresses(&source.to_string()), addresses(SPL_TOKEN_TRANSFER));
}

#[test]
fn compiles_the_token_2022_builder_call() {
    let compiled = compile_implementation(TOKEN_2022_TRANSFER, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let call = implementation.instructions().unwrap().first().unwrap();

    assert_eq!(implementation.recipe(), Ok(RecipeKind::Program));
    assert_eq!(
        implementation.instruction_accounts(call).unwrap(),
        &[Index::new(0), Index::new(1), Index::new(2), Index::new(3), Index::new(4)]
    );
    assert_eq!(implementation.instruction_segments(call).unwrap().len(), 4);
    assert_eq!(implementation.implementation_post_conditions().unwrap().len(), 2);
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

    assert_eq!(last, Segment::reference(ValueRef::BUMPS, Encoding::Borsh));

    assert_eq!(compile_implementation(&static_bumps, &catalog()).unwrap_err().codes(), [Code::ReferenceNotAllowed]);
}

#[test]
fn names_the_input_that_a_typo_meant() {
    let text = edit(SYSTEM_TRANSFER, r#""{inputs.amount}", "encoding""#, r#""{inputs.amout}", "encoding""#);
    let report = compile_implementation(&text, &catalog()).unwrap_err();
    let rendered = report.render("system-transfer/1.0.0.json", &text);

    assert_eq!(report.codes(), [Code::UnknownReference]);
    assert!(rendered.contains("--> system-transfer/1.0.0.json:26:22"), "{rendered}");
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
    let account = r#"{ "name": "mint", "address": "{inputs.mint}" }"#;
    let payer = r#"{ "name": "mint", "address": "{inputs.mint}", "statedPayer": true }"#;
    let one = edit(TOKEN_2022_TRANSFER, account, payer);
    let two = edit(&one, r#""address": "{inputs.to}""#, r#""address": "{inputs.to}", "statedPayer": true"#);
    let static_payer = edit(SYSTEM_TRANSFER, r#""writable": true, "signer": true"#, r#""statedPayer": true"#);

    assert!(compile_implementation(&one, &catalog()).is_ok());
    assert_eq!(compile_implementation(&two, &catalog()).unwrap_err().codes(), [Code::StatedPayer]);
    assert_eq!(compile_implementation(&static_payer, &catalog()).unwrap_err().codes(), [Code::StatedPayer]);
}

#[test]
fn reports_every_finding_in_one_pass() {
    let text = edit(SPL_TOKEN_TRANSFER, r#""name": "source""#, r#""name": "sorce""#);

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
fn declared(fields: &str) -> Result<crate::CompiledImplementation, crate::diagnostic::Report> {
    let text = format!("{}, {fields} }}", SYSTEM_TRANSFER.trim_end().trim_end_matches('}'));

    compile_implementation(&text, &catalog())
}

/// An account kind names its owner, a discriminator, a length, and each authority with its tag.
#[test]
fn compiles_an_account_kind() {
    let fields = r#""accountKinds": [{ "name": "test vault", "owner": "11111111111111111111111111111111", "discriminator": "aa",
                         "dataLength": "41", "authorities": [{ "offset": "9", "tag": "01" }] }]"#;
    let compiled = declared(fields).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let [kind] = implementation.account_kinds().unwrap() else { panic!("one kind") };
    let [authority] = implementation.kind_authorities(kind).unwrap() else { panic!("one authority") };

    assert_eq!(implementation.text(kind.name).unwrap(), b"test vault");
    assert_eq!((kind.data_len.get(), authority.offset.get()), (41, 9));
    assert_eq!(implementation.text(authority.tag).unwrap(), [1]);
}

/// `funderSlots` no longer exists, and its finding says so.
#[test]
fn refuses_funder_slots_as_a_key_that_no_longer_exists() {
    let report = declared(r#""funderSlots": [{ "program": "{accounts.to}", "account": "1" }]"#).unwrap_err();

    assert_eq!(report.codes(), [Code::UnknownKey]);
    assert!(format!("{report:?}").contains("no longer exists"), "{report:?}");
}

#[test]
fn refuses_a_kind_with_no_authority_or_a_long_tag() {
    let no_authority =
        r#""accountKinds": [{ "name": "vault", "owner": "11111111111111111111111111111111", "authorities": [] }]"#;
    let long_tag = r#""accountKinds": [{ "name": "vault", "owner": "11111111111111111111111111111111",
                                        "authorities": [{ "offset": "8", "tag": "0102030405" }] }]"#;
    let tag_before_start = r#""accountKinds": [{ "name": "vault", "owner": "11111111111111111111111111111111",
                                               "authorities": [{ "offset": "0", "tag": "01" }] }]"#;

    assert!(declared(no_authority).unwrap_err().codes().contains(&Code::MissingKey));
    assert!(declared(long_tag).unwrap_err().codes().contains(&Code::LimitExceeded));
    assert!(declared(tag_before_start).unwrap_err().codes().contains(&Code::InvalidValue));
}

/// Only an implementation of an interface with an `intent` input, whose recipe names a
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
    let [hint, _] = implementation.applies_checks().unwrap() else { panic!("two hints") };
    let subject = hint.applies().unwrap().subject().account().map(usize::from).unwrap();
    let account = implementation.accounts().unwrap().get(subject).unwrap();

    assert!(account.address().is_ok_and(|address| matches!(address, intents_spec::AddressSource::Ata { .. })));
    assert!(named("{accounts.nothing}").is_err());
}

/// A hint takes a Token-2022 extension by its name.
#[test]
fn an_owner_hint_names_a_token_2022_extension() {
    let hint = r#""withoutExtension": "transferFeeConfig""#;
    let with = |text: &str| edit(TOKEN_2022_TRANSFER, hint, text);

    let compiled = compile_implementation(TOKEN_2022_TRANSFER, &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let [check] = implementation.applies_checks().unwrap() else { panic!("one hint") };
    let check = check.applies().unwrap();
    assert_eq!(check.kind(), intents_spec::AppliesKind::LacksExtension);
    assert!(matches!(check, intents_spec::Applies::LacksExtension { extension, .. } if extension.get() == 1));

    let has = compile_implementation(&with(r#""extension": "transferFeeConfig""#), &catalog()).unwrap();
    let [check] = Implementation::parse(&has.bytes).unwrap().applies_checks().unwrap() else { panic!("one hint") };
    assert_eq!(check.applies().map(|check| check.kind()), Ok(intents_spec::AppliesKind::HasExtension));

    for text in [
        r#""extension": "transferFees""#,
        r#""extension": "transferFeeConfig", "withoutExtension": "transferHook""#,
        r#""extension": "transferFeeConfig", "discriminator": "01""#,
    ] {
        let codes = compile_implementation(&with(text), &catalog()).unwrap_err().codes();
        assert!(codes.contains(&Code::InvalidValue), "{text}: {codes:?}");
    }
}

const TOKEN_2022_BUILDER: &str = "Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp";
const RESULT_SEEDS: &str =
    r#"[{ "value": "result", "encoding": "utf8" }, { "value": "{payers.rent}", "encoding": "address" }]"#;

/// The Token-2022 builder call with `account` after its last account.
fn with_builder_account(account: &str) -> String {
    let last = r#""tokenProgram": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb" } } }
    ],"#;

    edit(TOKEN_2022_TRANSFER, last, &last.replace("} } }\n", &format!("}} }} }},\n      {account}\n")))
}

fn result_account(name: &str, flags: &str, program: &str, seeds: &str) -> String {
    format!(
        r#"{{ "name": "{name}", {flags}, "address": {{ "pda": {{ "program": "{program}", "seeds": {seeds} }} }} }}"#
    )
}

fn compiled_codes(text: &str) -> Vec<Code> {
    compile_implementation(text, &catalog()).unwrap_err().codes()
}

#[test]
fn a_builder_call_names_one_writable_result_account() {
    let account = result_account("result", r#""writable": true, "result": true"#, TOKEN_2022_BUILDER, RESULT_SEEDS);
    let compiled = compile_implementation(&with_builder_account(&account), &catalog()).unwrap();
    let implementation = Implementation::parse(&compiled.bytes).unwrap();
    let result = implementation.accounts().unwrap().get(5).unwrap();

    assert!(result.result() && result.writable() && !result.signer());
}

#[test]
fn a_result_account_is_writable_and_in_a_builder_call() {
    let readonly = result_account("result", r#""result": true"#, TOKEN_2022_BUILDER, RESULT_SEEDS);
    let in_static = edit(SYSTEM_TRANSFER, r#""writable": true }"#, r#""writable": true, "result": true }"#);

    assert_eq!(compiled_codes(&with_builder_account(&readonly)), [Code::ResultAccount]);
    assert_eq!(compiled_codes(&in_static), [Code::ResultAccount]);
}

#[test]
fn only_one_account_of_a_builder_call_is_the_result_account() {
    let flags = r#""writable": true, "result": true"#;
    let first = result_account("result", flags, TOKEN_2022_BUILDER, RESULT_SEEDS);
    let second = result_account("other", flags, TOKEN_2022_BUILDER, RESULT_SEEDS);

    assert_eq!(compiled_codes(&with_builder_account(&format!("{first}, {second}"))), [Code::ResultAccount]);
}

#[test]
fn the_result_account_is_the_result_pda_of_the_builder_program() {
    let flags = r#""writable": true, "result": true"#;
    let token_program = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
    let swapped = r#"[{ "value": "{payers.rent}", "encoding": "address" }, { "value": "result", "encoding": "utf8" }]"#;
    let other_seed =
        r#"[{ "value": "results", "encoding": "utf8" }, { "value": "{payers.rent}", "encoding": "address" }]"#;
    let extra_seed = RESULT_SEEDS.replace("}]", r#"}, { "value": "00", "encoding": "hex" }]"#);

    let wrong = [
        result_account("result", flags, token_program, RESULT_SEEDS),
        result_account("result", flags, TOKEN_2022_BUILDER, swapped),
        result_account("result", flags, TOKEN_2022_BUILDER, other_seed),
        result_account("result", flags, TOKEN_2022_BUILDER, &extra_seed),
        format!(r#"{{ "name": "result", {flags}, "address": "{{inputs.to}}" }}"#),
    ];

    for account in wrong {
        let report = compile_implementation(&with_builder_account(&account), &catalog()).unwrap_err();
        let [diagnostic] = report.diagnostics.as_slice() else { panic!("{account}: {:?}", report.diagnostics) };

        assert_eq!(diagnostic.code, Code::ResultAccount, "{account}");
        assert_eq!(diagnostic.pointer, "/recipe/accounts/5/address", "{account}");
    }
}

#[test]
fn runs_is_execute_unless_the_implementation_runs_direct() {
    let direct = edit(SYSTEM_TRANSFER, r#""implements""#, r#""runs": "direct", "implements""#);
    let execute = edit(SYSTEM_TRANSFER, r#""implements""#, r#""runs": "execute", "implements""#);
    let unknown = edit(SYSTEM_TRANSFER, r#""implements""#, r#""runs": "later", "implements""#);
    let direct_bytes = compile_implementation(&direct, &catalog()).unwrap().bytes;
    let default_bytes = compile_implementation(SYSTEM_TRANSFER, &catalog()).unwrap().bytes;

    assert_eq!(Implementation::parse(&direct_bytes).unwrap().runs(), Ok(Runs::Direct));
    assert_eq!(Implementation::parse(&default_bytes).unwrap().runs(), Ok(Runs::Execute));
    assert_eq!(compile_implementation(&execute, &catalog()).unwrap().bytes, default_bytes);
    assert_eq!(compiled_codes(&unknown), [Code::InvalidValue]);
}

/// `check_direct` has no fee payer, so a direct implementation must not name one (trap 15).
#[test]
fn a_direct_implementation_cannot_name_the_fee_payer() {
    let direct = edit(SYSTEM_TRANSFER, r#""implements""#, r#""runs": "direct", "implements""#);
    let fee_payer = edit(&direct, r#""address": "{inputs.to}""#, r#""address": "{payers.fee}""#);

    assert_eq!(compiled_codes(&fee_payer), [Code::ReferenceNotAllowed]);
}

/// A direct op has no postconditions, so its recipe is one that `check_direct` builds again.
#[test]
fn a_direct_implementation_refuses_a_remote_recipe() {
    let direct = edit(REMOTE_TRANSFER, r#""implements""#, r#""runs": "direct", "implements""#);

    assert_eq!(compiled_codes(&direct), [Code::DirectRecipe]);
}

const STATED_RESTRICTIONS: &str = r#""restrictions": {
    "prohibited": ["US", "CA", "US"],
    "qualifiedOnly": ["GB"],
    "requiresKyc": null,
    "geographicallyRestricted": true,
    "termsUrl": "https://example.com/terms",
    "reviewedAt": "2026-11-30"
  }"#;

fn decompiled(bytes: &[u8]) -> serde_json::Value {
    let interface = catalog().interfaces().next().unwrap().bytes.clone();
    let organizations = [(crate::test_support::SOLANA_ORG, "chewing.glass".to_owned())].into_iter().collect();

    crate::decompile_implementation(bytes, &interface, &organizations).unwrap()
}

#[test]
fn stated_restrictions_compile_and_decompile_to_the_same_bytes() {
    let text = edit(SYSTEM_TRANSFER, r#""restrictions": "notStated""#, STATED_RESTRICTIONS);
    let compiled = compile_implementation(&text, &catalog()).unwrap();
    let decompiled = decompiled(&compiled.bytes);
    let recompiled = compile_implementation(&decompiled.to_string(), &catalog()).unwrap();

    assert_eq!(
        decompiled["restrictions"],
        serde_json::json!({
            "prohibited": ["CA", "US"],
            "qualifiedOnly": ["GB"],
            "requiresKyc": null,
            "requiresKyb": null,
            "geographicallyRestricted": true,
            "protocolScreens": null,
            "termsUrl": "https://example.com/terms",
            "reviewedAt": "2026-11-30",
        })
    );
    assert_eq!(recompiled.bytes, compiled.bytes);
}

#[test]
fn restrictions_that_are_not_stated_are_zero_and_the_decompiler_writes_them() {
    let without_key = edit(SYSTEM_TRANSFER, "  \"restrictions\": \"notStated\",\n", "");
    let stated = compile_implementation(SYSTEM_TRANSFER, &catalog()).unwrap();
    let absent = compile_implementation(&without_key, &catalog()).unwrap();
    let implementation = Implementation::parse(&stated.bytes).unwrap();

    assert_eq!(absent.bytes, stated.bytes);
    assert_eq!(implementation.restrictions(), Ok(intents_spec::Restrictions::NotStated));
    assert_eq!(decompiled(&absent.bytes)["restrictions"], "notStated");
}

#[test]
fn the_compiler_refuses_restrictions_that_do_not_read() {
    for restrictions in [
        r#""restrictions": { "prohibited": ["us"] }"#,
        r#""restrictions": { "prohibited": ["XX"] }"#,
        r#""restrictions": { "termsUrl": "http://example.com/terms" }"#,
        r#""restrictions": "none""#,
    ] {
        let text = edit(SYSTEM_TRANSFER, r#""restrictions": "notStated""#, restrictions);

        assert_eq!(compiled_codes(&text), [Code::InvalidValue], "{restrictions}");
    }
}

#[test]
fn an_interface_states_no_restrictions() {
    let text = edit(TOKEN_TRANSFER, r#""kind": "interface","#, r#""kind": "interface", "restrictions": "notStated","#);
    let report = publishers().compile_interface(&text).unwrap_err();

    assert_eq!(report.codes(), [Code::UnknownKey]);
    assert!(report.diagnostics.iter().any(|diagnostic| diagnostic.pointer == "/restrictions"));
}
