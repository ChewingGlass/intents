//! The message and the guarantees of a step whose inputs read landed outputs of earlier steps.

use intents_engine::{NoAccounts, Payers, Recipe, Resolution};
use intents_render::{ChainedText, RenderError, Values};
use intents_spec::{Address, Index};

use crate::test_support::Compiled;

const OWNER: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const POOL: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
const SOL_AMOUNT: Index<intents_spec::wire::Inputs> = Index::new(2);
const TOKEN_AMOUNT: Index<intents_spec::wire::Inputs> = Index::new(4);

const ADD: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "chewing.glass/test.add",
  "version": "1.0.0",
  "inputs": [
    { "name": "owner", "type": "address", "signer": true },
    { "name": "pool", "type": "address" },
    { "name": "amountA", "type": "u64", "display": { "amount": { "mint": "11111111111111111111111111111111" } } },
    { "name": "mintB", "type": "mint" },
    { "name": "amountB", "type": "u64" }
  ],
  "outputs": [],
  "display": "{inputs.owner} adds {inputs.amountA} SOL and {inputs.amountB} {inputs.mintB} to {inputs.pool}",
  "postConditions": [
    { "outflow": { "from": "{inputs.owner}", "mint": "11111111111111111111111111111111", "max": "{inputs.amountA}" } },
    { "outflow": { "from": "{inputs.owner}", "mint": "{inputs.mintB}", "max": "{inputs.amountB}" } },
    {
      "delegates": {
        "from": "{inputs.owner}",
        "mint": "{inputs.mintB}",
        "to": "{inputs.pool}",
        "max": "{inputs.amountB}"
      }
    }
  ]
}"#;

const ADD_REMOTELY: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/test-add",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/test.add@^1",
  "message": "add {inputs.amountA} SOL and {inputs.amountB} of {inputs.mintB} from {inputs.owner} to {inputs.pool}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/add", "returns": "instructions" },
  "postConditions": [{ "invokesOnly": ["11111111111111111111111111111111"] }]
}"#;

const NOTE: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "chewing.glass/test.add",
  "version": "1.0.0",
  "inputs": [
    { "name": "memo", "type": "string" },
    { "name": "amount", "type": "u64", "affects": false }
  ],
  "outputs": [],
  "display": "note {inputs.memo} with {inputs.amount}",
  "postConditions": []
}"#;

struct Text {
    message: String,
    guarantees: Vec<String>,
}

/// The text of `implementation` with the inputs `inputs`, which are the members of a JSON object.
fn render(
    interface: &str,
    implementation: &str,
    inputs: &str,
    chained: &[ChainedText<'_>],
) -> Result<Text, RenderError> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/test.add@^1",
             "implementation": "chewing.glass/test-add@^1", "inputs": {{ {inputs} }} }}"#
    );
    let compiled = Compiled::compile_with_interface(interface, implementation, &intent);
    let nobody = Address::default();
    let payers = Payers { fee: &nobody, rent: &nobody };
    let mut recipe = Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers).unwrap();
    assert!(matches!(recipe.resolve(&NoAccounts).unwrap(), Resolution::Complete));
    let values = Values { chained, ..Values::new(&recipe, &NoAccounts) };

    Ok(Text { message: values.message("org")?.outcome, guarantees: values.guarantees()? })
}

fn text(sol: u64, chained: &[ChainedText<'_>]) -> Text {
    render(ADD, ADD_REMOTELY, &amounts(sol, 70), chained).unwrap()
}

fn amounts(sol: u64, tokens: u64) -> String {
    format!(r#""owner": "{OWNER}", "pool": "{POOL}", "amountA": "{sol}", "mintB": "{POOL}", "amountB": "{tokens}""#)
}

/// The message of [`NOTE`] with `memo`, where the amount is chained.
fn note(template: &str, memo: &str) -> Result<String, RenderError> {
    let message = ADD_REMOTELY.lines().find(|line| line.contains("\"message\"")).unwrap();
    let implementation = ADD_REMOTELY.replace(message, &format!(r#""message": "{template}","#));
    let chained = [ChainedText { input: Index::new(1), output: "received", step: 0 }];
    let inputs = format!(r#""memo": "{memo}", "amount": "5""#);

    render(NOTE, &implementation, &inputs, &chained).map(|text| text.message)
}

#[test]
fn a_chained_input_names_its_source() {
    let chained = [ChainedText { input: SOL_AMOUNT, output: "received", step: 0 }];
    let Text { message, guarantees } = text(0, &chained);

    assert_eq!(message, format!("add {{step 1 received}} SOL and 70 of {POOL} from {OWNER} to {POOL}"));
    assert_eq!(guarantees[0], format!("At most the SOL of {{step 1 received}} leaves {OWNER}"));
    assert_eq!(guarantees[1], format!("At most 70 base units of {POOL} leaves {OWNER}"));
}

#[test]
fn each_chained_input_prints_its_own_source() {
    let chained = [
        ChainedText { input: SOL_AMOUNT, output: "received", step: 0 },
        ChainedText { input: TOKEN_AMOUNT, output: "receivedB", step: 1 },
    ];
    let Text { message, guarantees } = text(0, &chained);

    assert_eq!(
        message,
        format!("add {{step 1 received}} SOL and {{step 2 receivedB}} of {POOL} from {OWNER} to {POOL}")
    );
    assert_eq!(
        guarantees[2],
        format!("{POOL} may take at most the {POOL} of {{step 2 receivedB}} from each {OWNER} account that this intent writes")
    );
}

/// The intent states zero, and the step spends the whole output.
#[test]
fn a_chained_maximum_never_reads_as_no_outflow() {
    let chained = [ChainedText { input: SOL_AMOUNT, output: "received", step: 0 }];

    assert_eq!(text(0, &[]).guarantees[0], format!("No SOL leaves {OWNER}"));
    assert_eq!(text(0, &chained).guarantees[0], format!("At most the SOL of {{step 1 received}} leaves {OWNER}"));
}

/// Each sentence that reads the amount of a chained input reads the output, not the stated zero.
#[test]
fn a_guarantee_never_reads_the_stated_zero() {
    const CONDITIONS: &str = r#""postConditions": ["#;
    let more = r#"
        { "inflow": { "to": "{inputs.pool}", "mint": "11111111111111111111111111111111", "min": "{inputs.amountA}" } },
        { "noOtherOutflows": { "from": "{inputs.owner}" } },"#;
    let interface = ADD.replace(CONDITIONS, &format!("{CONDITIONS}{more}"));
    let chained = [ChainedText { input: SOL_AMOUNT, output: "received", step: 0 }];
    let guarantees = |chained| render(&interface, ADD_REMOTELY, &amounts(0, 0), chained).unwrap().guarantees;

    let stated = guarantees(&[]);
    assert_eq!(stated[0], format!("At least 0 SOL arrives in {POOL}"));
    assert!(stated[1].starts_with("No SOL or token leaves"), "{}", stated[1]);

    let read = guarantees(&chained);
    assert_eq!(read[0], format!("At least the SOL of {{step 1 received}} arrives in {POOL}"));
    assert!(read[1].starts_with("No other SOL or token leaves"), "{}", read[1]);
}

#[test]
fn a_message_that_omits_a_chained_input_does_not_render() {
    assert_eq!(note("note {inputs.memo}", "hi"), Err(RenderError::ChainedInputOmitted));

    let segment = note("note {inputs.memo}[; sends {inputs.amount}]", "hi").unwrap();
    assert_eq!(segment, "note hi; sends {step 1 received}");
}

#[test]
fn a_string_cannot_print_a_reference() {
    let printed = note("note {inputs.memo} then {inputs.amount}", "{step 1 received}").unwrap();

    assert_eq!(printed, r#"note "{step 1 received}" then {step 1 received}"#);
}

/// `publish` does not check the name of an output.
#[test]
fn an_output_name_that_can_forge_text_does_not_render() {
    for output in ["", "received} SOL to Bob", "received to", "received, at least 9"] {
        let chained = [ChainedText { input: SOL_AMOUNT, output, step: 0 }];

        assert_eq!(
            render(ADD, ADD_REMOTELY, &amounts(0, 70), &chained).err(),
            Some(RenderError::UnsafeText),
            "{output}"
        );
    }
}
