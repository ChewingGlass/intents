use base64::Engine as _;
use intents_compiler::Catalog;
use intents_planner::{AccountMeta, REGISTRY_PROGRAM};
use intents_registry_client::{
    name_hash, organization_address, IMPLEMENTATION_DISCRIMINATOR, INTERFACE_DISCRIMINATOR, ORGANIZATION_DISCRIMINATOR,
    VERSION_DOCUMENT_OFFSET,
};
use intents_spec::invocation::execute_args::{AccountCount, ExecuteArgsView, StepView};
use intents_spec::{AccountRole, Intent};
use serde_json::Value;

use super::*;
use crate::{request_documents::VersionAddresses, signing_review::signing_review_json};

const OWNER: Address = Address([13; 32]);
const RECIPIENT: Address = Address([14; 32]);
const ORGANIZATION: &str = "chewing.glass";

fn review(request: &Value, message: &WireMessage, accounts: &[(Address, Option<Account>)]) -> Value {
    let mut request = request.clone();
    request["message"] = json!(base64::engine::general_purpose::STANDARD.encode(message.bytes()));

    signing_review_json(&encoded(request.to_string().as_bytes(), accounts))
}

fn account(owner: Address, data: Vec<u8>) -> Account {
    Account { owner, lamports: 1, data }
}

fn version(discriminator: [u8; 8], document: &[u8]) -> Account {
    let length = VERSION_DOCUMENT_OFFSET.checked_sub(discriminator.len()).unwrap();
    let data = [discriminator.as_slice(), &vec![0; length], document].concat();

    account(REGISTRY_PROGRAM, data)
}

fn organization() -> Account {
    let mut name = [0; 64];
    name.get_mut(..ORGANIZATION.len()).unwrap().copy_from_slice(ORGANIZATION.as_bytes());
    let length = [u8::try_from(ORGANIZATION.len()).unwrap()];

    account(
        REGISTRY_PROGRAM,
        [ORGANIZATION_DISCRIMINATOR.as_slice(), &[0; 32], &name_hash(ORGANIZATION), &length, &name].concat(),
    )
}

fn requested_intent() -> Value {
    json!({
        "interface": "chewing.glass/token.transfer@^1",
        "implementation": "chewing.glass/system.token.transfer@^1",
        "inputs": {
            "from": base58(&FEE_PAYER),
            "to": base58(&RECIPIENT),
            "mint": base58(&Address([0; 32])),
            "amount": {"decimal":"1.5"},
        },
    })
}

fn catalog() -> Catalog {
    let mut catalog = Catalog::default().with_publisher(ORGANIZATION, organization_address(ORGANIZATION).unwrap());
    catalog
        .compile_interface(include_str!("../../../../../definitions/chewing.glass/interfaces/token/transfer.json"))
        .unwrap();
    catalog
        .compile_implementation(include_str!(
            "../../../../../definitions/chewing.glass/implementations/system/token/transfer.json"
        ))
        .unwrap();

    catalog
}

struct RegistryFixture {
    message: WireMessage,
    accounts: Vec<(Address, Option<Account>)>,
}

fn registry_fixture(intent: &Value) -> RegistryFixture {
    let mut expected = intent.clone();
    expected["inputs"]["amount"] = json!("1500000000");
    let source = crate::request_documents::intent_source(&expected).unwrap().to_string();
    let catalog = catalog();
    let compiled = catalog.compile_intent(&source).unwrap();
    let versions = VersionAddresses::for_intent(&Intent::parse(&compiled.bytes).unwrap()).unwrap();
    let publisher = organization_address(ORGANIZATION).unwrap();
    let step = StepView {
        intent: &compiled.bytes,
        outputs: &[],
        bumps: &[],
        builder_bumps: &[],
        rent_cap: 0,
        accounts: &[0, 1, 2, 3, 4, 5, 6],
        chain_len: AccountCount::new(3),
        supplied: &[],
        nested_calls: &[],
        builder_program_data: AccountCount::new(0),
        chained: None,
    };
    let args = ExecuteArgsView {
        steps: vec![step],
        expires_at: 300,
        issued_at: 0,
        principal: None,
        relay_fee: None,
        guards: Vec::new(),
        labels: None,
    };
    let readonly = |address| AccountMeta { address, role: AccountRole::Readonly };
    let documents = [Address([8; 32]), Address([9; 32]), versions.interface, versions.implementation];
    let table = [Address([0; 32]), FEE_PAYER, RECIPIENT];
    let accounts = [
        AccountMeta { address: FEE_PAYER, role: AccountRole::WritableSigner },
        readonly(FEE_PAYER),
        readonly(Address([0; 32])),
    ];
    let execute = Instruction {
        program: REGISTRY_PROGRAM,
        accounts: accounts.into_iter().chain(documents.into_iter().chain(table).map(readonly)).collect(),
        data: args.instruction_data().unwrap(),
    };
    let transaction = Transaction { instructions: vec![execute], ..transaction() };
    let message = WireMessage::compile(&transaction, Hash::default(), MessageVersion::V1, &[]).unwrap();
    let accounts = vec![
        (versions.interface, Some(version(INTERFACE_DISCRIMINATOR, &compiled.interface.bytes))),
        (versions.implementation, Some(version(IMPLEMENTATION_DISCRIMINATOR, &compiled.implementation.bytes))),
        (publisher, Some(organization())),
        (intents_spec::values::mint::NATIVE_MINT, None),
    ];

    RegistryFixture { message, accounts }
}

#[test]
fn registry_review_binds_the_original_recipient_and_decimal() {
    let intent = requested_intent();
    let fixture = registry_fixture(&intent);
    let request = json!({
        "kind": "registry",
        "request": { "payers": { "fee": base58(&FEE_PAYER) }, "intents": [intent] },
    });

    let review_result = review(&request, &fixture.message, &fixture.accounts);
    assert_eq!(review_result["reviewed"]["signers"], json!([base58(&FEE_PAYER)]), "{review_result}");

    let mut substituted = request.clone();
    substituted["request"]["intents"][0]["inputs"]["to"] = json!(base58(&OWNER));
    assert_eq!(review(&substituted, &fixture.message, &fixture.accounts)["error"]["code"], "signingReview");

    let mut substituted = request;
    substituted["request"]["intents"][0]["inputs"]["amount"] = json!({ "decimal": "1.6" });
    assert_eq!(review(&substituted, &fixture.message, &fixture.accounts)["error"]["code"], "signingReview");
}

/// The transaction names no stored `execute`, so its text says that nothing checks a vote.
#[test]
fn a_request_that_names_a_stored_execute_refuses_a_transaction_without_it() {
    let mut intent = requested_intent();
    let fixture = registry_fixture(&intent);
    intent["storedExecutes"] = json!(["0102"]);
    let request = json!({
        "kind": "registry",
        "request": { "payers": { "fee": base58(&FEE_PAYER) }, "intents": [intent] },
    });

    let review_result = review(&request, &fixture.message, &fixture.accounts);
    let detail = review_result["error"].to_string();
    assert!(detail.contains("another stored `execute`"), "{review_result}");
}
