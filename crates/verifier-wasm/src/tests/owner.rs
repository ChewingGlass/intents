use base64::Engine as _;
use sdp_intents_check_call::bunker::{self, BUNKER_PROGRAM};
use sdp_intents_compiler::{Catalog, CompiledIntent};
use sdp_intents_planner::{json::from_base58, AccountMeta};
use sdp_intents_registry_client::{
    instruction_discriminator, name_hash, organization_address, scratch_address, IMPLEMENTATION_DISCRIMINATOR,
    INTERFACE_DISCRIMINATOR, ORGANIZATION_DISCRIMINATOR, VERSION_DOCUMENT_OFFSET,
};
use sdp_intents_spec::{AccountRole, Intent, REGISTRY_PROGRAM};
use serde_json::Value;

use super::*;
use crate::{owner_review::owner_review_json, relay::relay_json_answer, request_documents::VersionAddresses};

const OWNER: Address = Address([3; 32]);
const RECIPIENT: Address = Address([4; 32]);
const CREATE_KEY: Address = Address([6; 32]);

fn opened() -> bunker::BunkerAddresses {
    bunker::BunkerAddresses::opened_by(&CREATE_KEY).unwrap()
}
const ORGANIZATION: &str = "chewing.glass";

fn account(owner: Address, data: Vec<u8>) -> Account {
    Account { owner, lamports: 1, data }
}

fn control() -> Account {
    let header = bunker::BunkerHeaderV1::new(&OWNER, bunker::OwnerKind::Ed25519, &CREATE_KEY);

    account(BUNKER_PROGRAM, header.account_data(&[]).unwrap())
}

fn clock() -> (Address, Option<Account>) {
    let address = from_base58("SysvarC1ock11111111111111111111111111111111").unwrap();
    let owner = from_base58("Sysvar1111111111111111111111111111111111111").unwrap();
    let data = [[0; 32].as_slice(), &200i64.to_le_bytes()].concat();

    (address, Some(account(owner, data)))
}

fn version(discriminator: [u8; 8], document: &[u8]) -> Account {
    let header = [discriminator.as_slice(), &[0; VERSION_DOCUMENT_OFFSET - 8]].concat();

    account(REGISTRY_PROGRAM, [header.as_slice(), document].concat())
}

fn organization() -> Account {
    let mut name = [0; 64];
    name[..ORGANIZATION.len()].copy_from_slice(ORGANIZATION.as_bytes());
    let length = [u8::try_from(ORGANIZATION.len()).unwrap()];

    account(
        REGISTRY_PROGRAM,
        [ORGANIZATION_DISCRIMINATOR.as_slice(), &[0; 32], &name_hash(ORGANIZATION), &length, &name].concat(),
    )
}

#[test]
fn cancel_text_uses_the_configured_network_and_the_owners_chain_nonce() {
    let addresses = opened();
    let control = control();
    let nonce = bunker::nonces(&control.data).unwrap().epoch_nonce().text();
    let request = json!({
        "kind": "cancel",
        "owner": base58(&OWNER),
        "bunker": base58(&addresses.bunker()),
        "vaultIndex": 0,
        "vault": base58(&addresses.vault()),
        "cluster": "devnet",
    });
    let text = request.to_string();
    let target = [(addresses.bunker(), Some(control))];

    assert_eq!(owner_review_json(&encoded(text.as_bytes(), &[])), json!({ "fetch": [base58(&addresses.bunker())] }));
    assert_eq!(
        owner_review_json(&encoded(text.as_bytes(), &target)),
        json!({
            "reviewed": {
                "text": format!(
                    "cancel every unexecuted text of vault {}\n\nNetwork: Devnet\nNonce: {nonce}",
                    base58(&addresses.vault())
                ),
                "nonce": nonce,
                "hardwareReadable": true,
            }
        })
    );
}

/// The page renders the open text itself. A bunker that is open has no open text.
#[test]
fn open_text_names_the_bunker_the_vault_and_the_network() {
    let addresses = opened();
    let request = json!({
        "kind": "open",
        "owner": base58(&OWNER),
        "createKey": base58(&CREATE_KEY),
        "vault": base58(&addresses.vault()),
        "cluster": "devnet",
    });
    let text = request.to_string();
    let absent = [(addresses.bunker(), None)];
    let opened = [(addresses.bunker(), Some(control()))];

    assert_eq!(owner_review_json(&encoded(text.as_bytes(), &[])), json!({ "fetch": [base58(&addresses.bunker())] }));
    assert_eq!(
        owner_review_json(&encoded(text.as_bytes(), &absent)),
        json!({
            "reviewed": {
                "text": format!(
                    "open bunker {} with vault {}\n\nNetwork: Devnet",
                    base58(&addresses.bunker()),
                    base58(&addresses.vault())
                ),
                "nonce": "",
                "hardwareReadable": true,
            }
        })
    );
    assert_eq!(owner_review_json(&encoded(text.as_bytes(), &opened))["error"]["code"], "ownerAuthorization");
}

/// A request whose vault is not the vault of its bunker and index, or of its create key, is refused
/// before any read.
#[test]
fn a_request_names_the_vault_that_its_bunker_derives() {
    let other = bunker::BunkerAddresses::of(opened().bunker(), 1).unwrap();
    let cancel = json!({
        "kind": "cancel",
        "owner": base58(&OWNER),
        "bunker": base58(&opened().bunker()),
        "vaultIndex": 0,
        "vault": base58(&other.vault()),
        "cluster": "devnet",
    });
    let open = json!({
        "kind": "open",
        "owner": base58(&OWNER),
        "createKey": base58(&OWNER),
        "vault": base58(&opened().vault()),
        "cluster": "devnet",
    });

    for request in [cancel, open] {
        let answer = owner_review_json(&encoded(request.to_string().as_bytes(), &[]));
        assert_eq!(answer["error"]["code"], "ownerAuthorization", "{answer}");
    }
}

/// The cancel of vault 1 names that vault, and the lanes are the bunker's.
#[test]
fn a_cancel_names_its_vault() {
    let vault = bunker::BunkerAddresses::of(opened().bunker(), 1).unwrap();
    let request = json!({
        "kind": "cancel",
        "owner": base58(&OWNER),
        "bunker": base58(&vault.bunker()),
        "vaultIndex": 1,
        "vault": base58(&vault.vault()),
        "cluster": "devnet",
    });
    let target = [(vault.bunker(), Some(control()))];
    let answer = owner_review_json(&encoded(request.to_string().as_bytes(), &target));
    let text = answer["reviewed"]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));

    assert!(text.starts_with(&format!("cancel every unexecuted text of vault {}", base58(&vault.vault()))), "{text}");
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

fn transfer(vault: Address) -> Value {
    json!({
        "interface": "chewing.glass/token.transfer@^1",
        "implementation": "chewing.glass/system.token.transfer@^1",
        "inputs": {
            "from": base58(&vault),
            "to": base58(&RECIPIENT),
            "mint": base58(&Address([0; 32])),
            "amount": {"decimal":"1.5"},
        },
    })
}

struct Fixture {
    wire: WireMessage,
    chain: Vec<(Address, Option<Account>)>,
    request: Value,
}

impl Fixture {
    fn new() -> Self {
        Self::signed(&bunker::TextSignature::unsigned().execute_tail().unwrap())
    }

    /// The fixture whose execute ends with `owner_signed`: the owner's envelope, the owner kind,
    /// then the signature.
    fn signed(owner_signed: &[u8]) -> Self {
        let addresses = opened();
        let control = control();
        let nonce = bunker::nonces(&control.data).unwrap().lane_nonce(bunker::Lane::L0);
        let requested = transfer(addresses.vault());
        let mut base_units = requested.clone();
        base_units["inputs"]["amount"] = json!("1500000000");
        let catalog = catalog();
        let source = crate::request_documents::intent_source(&base_units).unwrap().to_string();
        let compiled = catalog.compile_intent(&source).unwrap();
        let versions = VersionAddresses::for_intent(&Intent::parse(&compiled.bytes).unwrap()).unwrap();
        let keys = [
            FEE_PAYER,
            addresses.vault(),
            Address([8; 32]),
            Address([9; 32]),
            versions.interface,
            versions.implementation,
            scratch_address(&FEE_PAYER).unwrap(),
            Address([0; 32]),
        ];
        let compact = compact(&compiled, &keys);
        let data = [
            instruction_discriminator("execute").as_slice(),
            &[0, 0],
            &borsh(&compact),
            &100u64.to_le_bytes(),
            &[0],
            &nonce.value,
            owner_signed,
        ]
        .concat();
        let instruction = Instruction { program: BUNKER_PROGRAM, accounts: execute_accounts(addresses, keys), data };
        let transaction = Transaction { instructions: vec![instruction], ..transaction() };
        let wire = WireMessage::compile(&transaction, Hash::default(), MessageVersion::V1, &[]).unwrap();
        let chain = vec![
            (addresses.bunker(), Some(control)),
            (versions.interface, Some(version(INTERFACE_DISCRIMINATOR, &compiled.interface.bytes))),
            (versions.implementation, Some(version(IMPLEMENTATION_DISCRIMINATOR, &compiled.implementation.bytes))),
            (organization_address(ORGANIZATION).unwrap(), Some(organization())),
            (sdp_intents_spec::mint::NATIVE_MINT, None),
            clock(),
        ];
        let request = json!({
            "kind": "execute",
            "owner": base58(&OWNER),
            "bunker": base58(&addresses.bunker()),
            "vaultIndex": 0,
            "vault": base58(&addresses.vault()),
            "cluster": "mainnet",
            "lane": 0,
            "message": base64::engine::general_purpose::STANDARD.encode(wire.bytes()),
            "feePayer": base58(&FEE_PAYER),
            "relay": null,
            "intent": requested,
        });

        Self { wire, chain, request }
    }
}

fn execute_accounts(addresses: bunker::BunkerAddresses, keys: [Address; 8]) -> Vec<AccountMeta> {
    let fixed = [
        (addresses.bunker(), AccountRole::Writable),
        (addresses.vault(), AccountRole::Writable),
        (REGISTRY_PROGRAM, AccountRole::Readonly),
        (BUNKER_PROGRAM, AccountRole::Readonly),
        (BUNKER_PROGRAM, AccountRole::Readonly),
        (bunker::BUNKER_PAUSE, AccountRole::Readonly),
    ];
    let roles = [
        AccountRole::WritableSigner,
        AccountRole::Writable,
        AccountRole::Readonly,
        AccountRole::Readonly,
        AccountRole::Readonly,
        AccountRole::Readonly,
        AccountRole::Writable,
        AccountRole::Readonly,
    ];
    fixed.into_iter().chain(keys.into_iter().zip(roles)).map(|(address, role)| AccountMeta { address, role }).collect()
}

fn compact(compiled: &CompiledIntent<'_>, keys: &[Address]) -> Vec<u8> {
    let check = [
        instruction_discriminator("begin_inner_intent").as_slice(),
        &borsh(&compiled.bytes),
        &[0; 12],
        &0u64.to_le_bytes(),
        &[0, 0, 1],
        &300u64.to_le_bytes(),
        &[0; 10],
    ]
    .concat();

    sdp_intents_bunker_wire::compact(&check, keys).unwrap()
}

fn borsh(bytes: &[u8]) -> Vec<u8> {
    [&u32::try_from(bytes.len()).unwrap().to_le_bytes()[..], bytes].concat()
}

#[test]
fn review_renders_and_binds_an_execution_to_the_requested_inputs() {
    let fixture = Fixture::new();
    let review = owner_review_json(&encoded(fixture.request.to_string().as_bytes(), &fixture.chain));
    let text = review["reviewed"]["text"].as_str().unwrap_or_else(|| panic!("{review}"));
    assert!(text.contains("transfer 1.5 SOL"), "{text}");
    assert!(text.contains("\nVault: 0\nNetwork: Mainnet\n"), "{text}");
    assert!(!text.lines().any(|line| line.starts_with("Commitment v1: ")), "{text}");
    assert_eq!(review["reviewed"]["movements"][0]["amount"], "1500000000");

    let info = relay_json_answer(&encoded(fixture.wire.bytes(), &[]));
    assert_eq!(review["reviewed"]["commitment"], info["relay"]["commitment"]);

    let mut changed_request = fixture.request;
    changed_request["intent"]["inputs"]["amount"] = json!({"decimal":"1.6"});
    let rejected = owner_review_json(&encoded(changed_request.to_string().as_bytes(), &fixture.chain));

    assert_eq!(rejected["error"]["code"], "ownerAuthorization");
}

/// The owner's review commits to the transaction before the owner signs, so the relay's commitment
/// is the same whichever form the owner's wallet signed.
#[test]
fn the_relay_commitment_leaves_out_the_owners_envelope() {
    let review = owner_review_json(&encoded(Fixture::new().request.to_string().as_bytes(), &Fixture::new().chain));
    let wire = sdp_intents_bunker_text::offchain::v1_wire(&[OWNER.0]);
    let owner_signed = [&borsh(&wire)[..], &[0], &[0], &borsh(&[5; 64])].concat();
    let relay = relay_json_answer(&encoded(Fixture::signed(&owner_signed).wire.bytes(), &[]));

    assert_eq!(review["reviewed"]["commitment"], relay["relay"]["commitment"]);
    assert_eq!(relay["relay"]["signature"], bs58::encode([5; 64]).into_string());
}

/// An execute that reads the owner's signature from the fee payer's buffer commits to the same
/// review as the execute with the signature in its args, and names the buffer in place of it.
#[test]
fn a_buffered_execute_keeps_the_commitment_of_the_reviewed_execute() {
    let fixture = Fixture::new();
    let review = owner_review_json(&encoded(fixture.request.to_string().as_bytes(), &fixture.chain));
    let mut transaction = fixture.wire.decode(&[]).unwrap();
    let execute = &mut transaction.instructions[0];
    let unsigned_len =
        execute.data.len().saturating_sub(bunker::TextSignature::unsigned().execute_tail().unwrap().len());
    execute.data.truncate(unsigned_len);
    execute.data.extend_from_slice(&[&borsh(&[])[..], &[1]].concat());
    let bunker_address = opened().bunker();
    let buffer = bunker::signature_buffer_address(&bunker_address, &FEE_PAYER).unwrap();
    execute.accounts[bunker::execute_accounts::SIGNATURE_BUFFER] =
        AccountMeta { address: buffer, role: AccountRole::Writable };
    let wire = WireMessage::compile(&transaction, Hash::default(), MessageVersion::V1, &[]).unwrap();
    let relay = relay_json_answer(&encoded(wire.bytes(), &[]));

    assert_eq!(review["reviewed"]["commitment"], relay["relay"]["commitment"]);
    assert_eq!(relay["relay"]["signature"], Value::Null);
    assert_eq!(relay["relay"]["signatureBuffer"], base58(&buffer));
}

#[test]
fn relay_classification_uses_the_decoded_program() {
    let plain = WireMessage::compile(&transaction(), Hash::default(), MessageVersion::V1, &[]).unwrap();
    assert_eq!(relay_json_answer(&encoded(plain.bytes(), &[])), json!({ "relay": null }));

    let fixture = Fixture::new();
    let relay = relay_json_answer(&encoded(fixture.wire.bytes(), &[]));

    assert_eq!(relay["relay"]["feePayer"], base58(&FEE_PAYER));
    assert_eq!(relay["relay"]["coSigners"], json!([]));
}
