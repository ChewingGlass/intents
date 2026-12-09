use base64::Engine as _;
use sdp_intents_check_call::bunker;
use sdp_intents_compiler::Catalog;
use sdp_intents_planner::{json::from_base58, AccountMeta, REGISTRY_PROGRAM};
use sdp_intents_registry_client::{
    instruction_discriminator, name_hash, organization_address, scratch_address, IMPLEMENTATION_DISCRIMINATOR,
    INTERFACE_DISCRIMINATOR, ORGANIZATION_DISCRIMINATOR, VERSION_DOCUMENT_OFFSET,
};
use sdp_intents_spec::{AccountRole, Intent};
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

#[test]
fn setup_accepts_the_requested_registration_only() {
    let addresses = bunker::addresses(&OWNER).unwrap();
    let lookup = bunker::wallet_lookup_address(&addresses.vault).unwrap();
    let signature = [7; 64];
    let request = json!({
        "kind": "registration",
        "owner": base58(&OWNER),
        "vault": base58(&addresses.vault),
        "cluster": "mainnet",
        "feePayer": base58(&FEE_PAYER),
        "ownerKind": 0,
        "signature": bs58::encode(signature).into_string(),
    });
    let missing = [(addresses.bunker, None), (lookup, None)];
    let open = bunker::SignedOpen {
        kind: bunker::OwnerKind::Ed25519,
        signature: bunker::TextSignature::ed25519_text(&signature),
    };
    let setup = bunker::wallet_registration_transaction(FEE_PAYER, &OWNER, Some(&open)).unwrap();
    let valid = WireMessage::compile(&setup, Hash::default(), MessageVersion::V1, &[]).unwrap();

    assert_eq!(review(&request, &valid, &missing)["reviewed"]["signers"], json!([base58(&FEE_PAYER)]));

    let substituted = bunker::wallet_registration_transaction(FEE_PAYER, &RECIPIENT, Some(&open)).unwrap();
    let substituted = WireMessage::compile(&substituted, Hash::default(), MessageVersion::V1, &[]).unwrap();
    assert_eq!(review(&request, &substituted, &missing)["error"]["code"], "signingReview");

    let other_signature = bunker::TextSignature::ed25519_text(&[8; 64]);
    let resigned = bunker::SignedOpen { signature: other_signature, ..open };
    let resigned = bunker::wallet_registration_transaction(FEE_PAYER, &OWNER, Some(&resigned)).unwrap();
    let resigned = WireMessage::compile(&resigned, Hash::default(), MessageVersion::V1, &[]).unwrap();
    assert_eq!(review(&request, &resigned, &missing)["error"]["code"], "signingReview");
}

#[test]
fn settings_accept_only_the_requested_change_and_signature() {
    let addresses = bunker::addresses(&OWNER).unwrap();
    let lookup = bunker::wallet_lookup_address(&addresses.vault).unwrap();
    let control = [
        sdp_intents_registry_client::account_discriminator(bunker::BUNKER_ACCOUNT).as_slice(),
        &OWNER.0,
        &vec![0; sdp_intents_bunker_text::BUNKER_SCOPE_ENTRIES_OFFSET.saturating_sub(OWNER.0.len())],
    ]
    .concat();
    let scope = bunker::nonces(&control).unwrap().epoch_nonce();
    let maximum = bunker::MessageAge::try_from(300).unwrap();
    let window = bunker::MessageWindow::new(100, 300, 200, bunker::MessageAge::DEFAULT).unwrap();
    let settings = bunker::Settings {
        owner: &OWNER,
        owner_kind: bunker::OwnerKind::Ed25519,
        nonce: scope,
        cluster: "mainnet",
        window,
        maximum,
    };
    let call = bunker::settings_call(&settings).unwrap();
    let signature = [7; 64];
    let transaction =
        bunker::signed_transaction(&call, &bunker::TextSignature::ed25519_text(&signature), &FEE_PAYER).unwrap();
    let valid = WireMessage::compile(&transaction, Hash::default(), MessageVersion::V1, &[]).unwrap();
    let request = json!({
        "kind": "settings",
        "owner": base58(&OWNER),
        "vault": base58(&addresses.vault),
        "cluster": "mainnet",
        "feePayer": base58(&FEE_PAYER),
        "maxMessageAgeSeconds": 300,
        "issuedAt": 100,
        "expiresAt": 300,
        "signature": bs58::encode(signature).into_string(),
    });
    let accounts = settings_accounts(&addresses, lookup, control);

    assert_eq!(review(&request, &valid, &accounts)["reviewed"]["signers"], json!([base58(&FEE_PAYER)]));

    let changed =
        bunker::settings_call(&bunker::Settings { maximum: bunker::MessageAge::try_from(330).unwrap(), ..settings })
            .unwrap();
    let changed =
        bunker::signed_transaction(&changed, &bunker::TextSignature::ed25519_text(&signature), &FEE_PAYER).unwrap();
    let changed = WireMessage::compile(&changed, Hash::default(), MessageVersion::V1, &[]).unwrap();

    assert_eq!(review(&request, &changed, &accounts)["error"]["code"], "signingReview");
}

fn settings_accounts(
    addresses: &bunker::BunkerAddresses,
    lookup: Address,
    control: Vec<u8>,
) -> [(Address, Option<Account>); 3] {
    let policy =
        [sdp_intents_bunker_text::WALLET_LOOKUP_DISCRIMINATOR.as_slice(), &[1], &OWNER.0, &[255], &[0; 6]].concat();
    let clock = from_base58("SysvarC1ock11111111111111111111111111111111").unwrap();
    let sysvar = from_base58("Sysvar1111111111111111111111111111111111111").unwrap();

    [
        (addresses.bunker, Some(account(bunker::BUNKER_PROGRAM, control))),
        (lookup, Some(account(bunker::BUNKER_PROGRAM, policy))),
        (clock, Some(account(sysvar, [[0; 32].as_slice(), &200i64.to_le_bytes()].concat()))),
    ]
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
        "options": { "assertions": false },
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
        .compile_interface(include_str!("../../../../definitions/chewing.glass/interfaces/token/transfer.json"))
        .unwrap();
    catalog
        .compile_implementation(include_str!(
            "../../../../definitions/chewing.glass/implementations/system/token/transfer.json"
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
    let data = [
        instruction_discriminator("begin_intent").as_slice(),
        &u32::try_from(compiled.bytes.len()).unwrap().to_le_bytes(),
        &compiled.bytes,
        &[0; 16],
        &[0; 8],
        &[0, 1, 0],
        &300u64.to_le_bytes(),
        &[0; 8],
    ]
    .concat();
    let scratch = scratch_address(&FEE_PAYER).unwrap();
    let readonly = |address| AccountMeta { address, role: AccountRole::Readonly };
    let verify = Instruction {
        program: REGISTRY_PROGRAM,
        accounts: [
            Address([3; 32]),
            FEE_PAYER,
            FEE_PAYER,
            Address([8; 32]),
            Address([9; 32]),
            versions.interface,
            versions.implementation,
            scratch,
        ]
        .map(readonly)
        .to_vec(),
        data,
    };
    let transfer = Instruction {
        program: Address([0; 32]),
        accounts: [
            AccountMeta { address: FEE_PAYER, role: AccountRole::WritableSigner },
            AccountMeta { address: RECIPIENT, role: AccountRole::Writable },
        ]
        .to_vec(),
        data: [2u32.to_le_bytes().as_slice(), &1_500_000_000u64.to_le_bytes()].concat(),
    };
    let transaction = Transaction { instructions: vec![verify, transfer], ..transaction() };
    let message = WireMessage::compile(&transaction, Hash::default(), MessageVersion::V1, &[]).unwrap();
    let accounts = vec![
        (versions.interface, Some(version(INTERFACE_DISCRIMINATOR, &compiled.interface.bytes))),
        (versions.implementation, Some(version(IMPLEMENTATION_DISCRIMINATOR, &compiled.implementation.bytes))),
        (publisher, Some(organization())),
        (sdp_intents_spec::mint::NATIVE_MINT, None),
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
