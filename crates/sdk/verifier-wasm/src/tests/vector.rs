use base64::Engine as _;
use intents_check_call::vector::{
    signature_buffer, SignatureSlot, VectorPrograms, VectorTerms, VectorTransaction, VectorWallet,
};
use intents_compiler::Catalog;
use intents_engine::Payers;
use intents_owner_schemes::ml_dsa_44::SIGNATURE_LEN as ML_DSA_44_SIGNATURE;
use intents_planner::{json::from_base58, AccountMeta, Digests, Plan, PlannedIntent};
use intents_registry_client::{
    organization_address, organization_data, IMPLEMENTATION_DISCRIMINATOR, INTERFACE_DISCRIMINATOR, REGISTRY_PROGRAM,
    VERSION_DOCUMENT_OFFSET,
};
use intents_render::{MessagePart, PayerNames};
use intents_spec::chain::cluster::Cluster;
use intents_spec::invocation::execute_args::{AccountCount, AccountSlot, ChainedInputV1, ExecuteArgsView, StepView};
use intents_spec::AccountRole;
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};
use intents_vector_text::vector::IDENTITY_OFFSET;
use intents_vector_text::MessageAge;
use serde_json::Value;
use std::num::NonZeroU64;

use super::*;
use crate::request_documents::{plan_source, VersionAddresses};
use crate::signing_review::signing_review_json;

mod chained;
mod stored_wallet;

const OWNER_KEY: [u8; 32] = [13; 32];
const ML_DSA_44_KEY: [u8; 1_312] = [15; 1_312];
const RECIPIENT: Address = Address([14; 32]);
const ORGANIZATION: &str = "solana.org";
const CLUSTER: Cluster = Cluster::Localnet;
const NOW: u64 = 1_794_686_400;
const ISSUED_AT: u64 = NOW - 30;
const EXPIRES_AT: u64 = NOW + 60;
const RENT_CAP: u64 = 2_039_280;

/// The intents that the request asks for.
enum Flow {
    Transfers(usize),
    /// A pull, then a transfer of what it received. `Some` is what the transaction states in place
    /// of the requested reference.
    Chained {
        stated: Option<Vec<ChainedInputV1>>,
    },
}

impl Flow {
    fn requests(&self, system: Address) -> Vec<Value> {
        match self {
            Self::Transfers(count) => vec![requested(system); *count],
            Self::Chained { .. } => vec![chained::pull(system), chained::transfer_of_the_pull(system)],
        }
    }

    fn texts(&self, system: Address) -> Vec<String> {
        let transfer = |amount: &str| {
            format!(
                "solana.org/system.token.transfer@1.0.3\n\ntransfer {amount} SOL from {} to {}",
                base58(&system),
                base58(&RECIPIENT)
            )
        };

        match self {
            Self::Transfers(count) => vec![transfer("1.5"); *count],
            Self::Chained { .. } => vec![chained::pull_text(system), transfer("{step 1 received}")],
        }
    }

    /// The references of a step in the transaction, where `requested` are the ones of the request.
    fn stated(&self, requested: &[ChainedInputV1]) -> Vec<ChainedInputV1> {
        match self {
            Self::Chained { stated: Some(stated) } if !requested.is_empty() => stated.clone(),
            Self::Transfers(_) | Self::Chained { .. } => requested.to_vec(),
        }
    }
}

struct Fixture {
    system: Address,
    call: VectorTransaction,
    message: WireMessage,
    chain: Vec<(Address, Option<Account>)>,
    request: Value,
}

fn account(owner: Address, data: Vec<u8>) -> Account {
    Account { owner, lamports: 1, data }
}

fn version(discriminator: [u8; 8], document: &[u8]) -> Account {
    let length = VERSION_DOCUMENT_OFFSET.checked_sub(discriminator.len()).unwrap();

    account(REGISTRY_PROGRAM, [discriminator.as_slice(), &vec![0; length], document].concat())
}

fn organization() -> Account {
    account(REGISTRY_PROGRAM, organization_data(ORGANIZATION).unwrap())
}

/// The own scope of `system`, without entries, as the registry stores it.
fn own_scope(system: &Address) -> (Address, Option<Account>) {
    let mut data = vec![0; intents_spec::registry::scope::SCOPE_HEADER_LEN];
    data[..8].copy_from_slice(&intents_spec::registry::scope::SCOPE_DISCRIMINATOR);
    data[8] = intents_spec::registry::scope::SCOPE_VERSION;
    data[9] = 2;
    data[78..82].copy_from_slice(&300u32.to_le_bytes());
    data[8 + 108] = intents_spec::registry::scope::SCOPE_GUARDS_VERSION;

    (intents_registry_client::own_scope_address(system).unwrap(), Some(account(REGISTRY_PROGRAM, data)))
}

fn clock() -> (Address, Option<Account>) {
    let data = [&1_000u64.to_le_bytes()[..], &[0; 24], &i64::try_from(NOW).unwrap().to_le_bytes()].concat();
    let owner = from_base58("Sysvar1111111111111111111111111111111111111").unwrap();

    (from_base58("SysvarC1ock11111111111111111111111111111111").unwrap(), Some(account(owner, data)))
}

fn bumped(seeds: &[&[u8]], program: &Address) -> (Address, u8) {
    (0..=255u8).rev().find_map(|bump| intents_engine::program_address(seeds, bump, program).map(|a| (a, bump))).unwrap()
}

/// A Vector account that holds an Ed25519 key, with its main nonce.
fn wallet_account(programs: VectorPrograms) -> (Address, Account) {
    wallet_account_of(programs, programs.ed25519, &OWNER_KEY)
}

fn wallet_account_of(programs: VectorPrograms, verifier: Address, key: &[u8]) -> (Address, Account) {
    let seed = [21; 32];
    let (vector, bump) = bumped(&[b"vector", &seed], &programs.core);
    let (_, system_bump) = bumped(&[&vector.0], &programs.core);
    let tail = VectorIdentityTail { scope: VectorScope::Own, index: 0 }.bytes();
    let stored_len = u16::try_from(key.len().checked_add(tail.len()).unwrap()).unwrap().to_le_bytes();
    let mut header = [[33; 32], seed, verifier.0].concat();
    header.extend_from_slice(&[0; 8]);
    header.extend_from_slice(&[bump, system_bump, stored_len[0], stored_len[1]]);
    header.resize(IDENTITY_OFFSET, 0);

    (vector, account(programs.core, [header, key.to_vec(), tail.to_vec()].concat()))
}

fn catalog() -> Catalog {
    let mut catalog = Catalog::default().with_publisher(ORGANIZATION, organization_address(ORGANIZATION).unwrap());
    catalog
        .compile_interface(include_str!(
            "../../../../../definitions/solana.org/compiled/interfaces/token/transfer.json"
        ))
        .unwrap();
    catalog
        .compile_implementation(include_str!(
            "../../../../../definitions/solana.org/compiled/implementations/system/token/transfer.json"
        ))
        .unwrap();
    catalog.compile_interface(chained::PULL).unwrap();
    catalog.compile_implementation(chained::PULL_SOL).unwrap();

    catalog
}

fn requested(system: Address) -> Value {
    json!({
        "interface": "solana.org/token.transfer@^1",
        "implementation": "solana.org/system.token.transfer@^1",
        "inputs": {
            "from": base58(&system),
            "to": base58(&RECIPIENT),
            "mint": base58(&Address([0; 32])),
            "amount": { "decimal": "1.5" },
        },
    })
}

/// `requested` with its amount in base units.
fn in_base_units(requested: &Value) -> Value {
    let mut command = requested.clone();
    if command["inputs"]["amount"]["decimal"] == "1.5" {
        command["inputs"]["amount"] = json!("1500000000");
    }

    command
}

/// The system wallet's position in the remaining accounts of the plan's `execute`.
const PRINCIPAL: u8 = 3;

/// A step of the plan's `execute`, as the service states it.
struct Stated {
    intent: Vec<u8>,
    versions: VersionAddresses,
    chained: Vec<ChainedInputV1>,
    text: String,
}

/// The part whose text is `text`: the implementation line, the outcome, and the details.
fn message_part(text: &str) -> MessagePart {
    let (implementation, rest) = text.split_once("\n\n").unwrap();
    let (outcome, details) = rest.split_once("\n\n").unwrap_or((rest, ""));
    let [implementation, outcome, details] = [implementation, outcome, details].map(String::from);

    MessagePart { implementation, outcome, details, payers: PayerNames::default() }
}

struct Bundle {
    steps: Vec<Stated>,
    relay: Option<NonZeroU64>,
}

fn step<'s>(stated: &'s Stated, accounts: &'s [u8]) -> StepView<'s> {
    StepView {
        intent: &stated.intent,
        outputs: &[],
        builder_stated: &[],
        rent_cap: RENT_CAP,
        accounts,
        chain_len: AccountCount::new(3),
        supplied: &[],
        nested_calls: &[],
        builder_program_data: AccountCount::new(0),
        chained: (!stated.chained.is_empty()).then_some(&stated.chained[..]),
    }
}

/// The plan that the service checks: one `execute` of `bundle.steps` from the system wallet.
fn plan(bundle: &Bundle, system: Address) -> Plan {
    let positions = [[0, 1, 5, 6, 2, PRINCIPAL, 4], [0, 1, 7, 8, 2, PRINCIPAL, 4]];
    let args = ExecuteArgsView {
        steps: bundle.steps.iter().zip(&positions).map(|(stated, accounts)| step(stated, accounts)).collect(),
        expires_at: EXPIRES_AT,
        issued_at: ISSUED_AT,
        principal: Some(AccountSlot::new(PRINCIPAL)),
        relay_fee: bundle.relay.map(NonZeroU64::get),
        guards: Vec::new(),
        labels: None,
    };
    let readonly = |address| AccountMeta { address, role: AccountRole::Readonly };
    let fixed = [FEE_PAYER, system, Address([0; 32])];
    let shared = [Address([8; 32]), Address([9; 32]), Address([0; 32]), system, RECIPIENT];
    let versions = bundle.steps.iter().flat_map(|stated| stated.versions.all());
    let execute = Instruction {
        program: REGISTRY_PROGRAM,
        accounts: fixed.into_iter().chain(shared).chain(versions).map(readonly).collect(),
        data: args.instruction_data().unwrap(),
    };
    let transfer = Instruction {
        program: Address([0; 32]),
        accounts: vec![
            AccountMeta { address: system, role: AccountRole::WritableSigner },
            AccountMeta { address: RECIPIENT, role: AccountRole::Writable },
        ],
        data: [2u32.to_le_bytes().as_slice(), &1_500_000_000u64.to_le_bytes()].concat(),
    };
    let planned = |stated: &Stated| PlannedIntent {
        intent: stated.intent.clone(),
        versions: intents_spec::IntentVersions {
            interface: stated.versions.interface,
            implementation: stated.versions.implementation,
        },
        chained: Vec::new(),
        part: message_part(&stated.text),
        message_accounts: vec![organization_address(ORGANIZATION).unwrap()],
        input_accounts: Vec::new(),
        display: String::new(),
        guarantees: Vec::new(),
        digests: Digests { interface: [0; 32], implementation: [0; 32] },
        builder: None,
        outputs: Vec::new(),
        builder_simulations: 0,
        verify: Some(0),
        span: 0..1,
        built: vec![transfer.clone()],
        direct: None,
        labels: None,
        signer_inputs: Vec::new(),
        kept_outputs: Vec::new(),
        measured_mints: Vec::new(),
    };

    Plan {
        message: String::new(),
        intents: bundle.steps.iter().map(planned).collect(),
        transaction: Transaction { instructions: vec![execute], ..transaction() },
        signatures: Vec::new(),
        units_consumed: 0,
        units_by_instruction: Vec::new(),
        frozen: None,
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with_steps(1)
    }

    /// A transaction whose `execute` holds `steps` copies of the transfer.
    fn with_steps(steps: usize) -> Self {
        Self::with_relay(steps, None)
    }

    /// [`Self::with_steps`] that pays `relay` lamports to the fee payer.
    fn with_relay(steps: usize, relay: Option<NonZeroU64>) -> Self {
        let programs = VectorPrograms::for_cluster(CLUSTER);

        Self::build(Flow::Transfers(steps), relay, wallet_account(programs), SignatureSlot::Inline)
    }

    /// A call of an ML-DSA-44 owner whose signature is in `slot`.
    fn mldsa44(slot: SignatureSlot) -> Self {
        let programs = VectorPrograms::for_cluster(CLUSTER);

        Self::build(Flow::Transfers(1), None, wallet_account_of(programs, programs.mldsa44, &ML_DSA_44_KEY), slot)
    }

    fn build(
        flow: Flow,
        relay: Option<NonZeroU64>,
        (vector, wallet_account): (Address, Account),
        slot: SignatureSlot,
    ) -> Self {
        let programs = VectorPrograms::for_cluster(CLUSTER);
        let wallet = VectorWallet::read(programs, vector, wallet_account.owner, &wallet_account.data).unwrap();
        let system = wallet.addresses.system;
        let requests = flow.requests(system);
        let commands: Vec<Value> = requests.iter().map(in_base_units).collect();
        let source = plan_source(&commands, Payers { fee: &FEE_PAYER, rent: &system }).to_string();
        let catalog = catalog();
        let compiled = catalog.compile_plan(&source).unwrap().intents;
        let versions: Vec<VersionAddresses> = compiled
            .iter()
            .map(|intent| {
                VersionAddresses::of_documents(&intent.interface.document_id, &intent.implementation.document_id)
                    .unwrap()
            })
            .collect();
        let steps = compiled
            .iter()
            .zip(&versions)
            .zip(flow.texts(system))
            .map(|((intent, versions), text)| Stated {
                intent: intent.bytes.clone(),
                versions: *versions,
                chained: flow.stated(&intent.chained),
                text,
            })
            .collect();
        let plan = plan(&Bundle { steps, relay }, system);
        let terms = VectorTerms {
            cluster: CLUSTER,
            signature: slot,
            issued_at: ISSUED_AT,
            now: NOW,
            maximum_age: MessageAge::DEFAULT,
            relay_fee: relay,
            lane: None,
        };
        let call = VectorTransaction::execute(&plan, &wallet, &terms).unwrap();
        let message = WireMessage::compile(&call.transaction, Hash::default(), MessageVersion::V1, &[]).unwrap();
        let documents = compiled.iter().zip(&versions).flat_map(|(intent, versions)| {
            [
                (versions.interface, Some(version(INTERFACE_DISCRIMINATOR, &intent.interface.bytes))),
                (versions.implementation, Some(version(IMPLEMENTATION_DISCRIMINATOR, &intent.implementation.bytes))),
            ]
        });
        let accounts = [
            (vector, Some(wallet_account.clone())),
            clock(),
            own_scope(&system),
            (organization_address(ORGANIZATION).unwrap(), Some(organization())),
            (intents_spec::values::mint::NATIVE_MINT, None),
        ];
        let chain = accounts.into_iter().chain(documents).collect();
        let request = json!({
            "kind": "vector",
            "cluster": CLUSTER.name(),
            "wallet": base58(&vector),
            "signer": match wallet.key.len() {
                32 => base58(&Address(OWNER_KEY)),
                _ => base64::engine::general_purpose::STANDARD.encode(ML_DSA_44_KEY),
            },
            "relay": relay.is_some(),
            "plan": { "payers": { "fee": base58(&FEE_PAYER) }, "intents": requests },
            "text": call.text.signed,
        });

        Self { system, call, message, chain, request }
    }

    /// The answer after every account that the review asks for and the chain does not hold reads as absent.
    fn review(&self, request: &Value) -> Value {
        let mut request = request.clone();
        request["message"] = json!(base64::engine::general_purpose::STANDARD.encode(self.message.bytes()));
        let mut chain = self.chain.clone();
        for _ in 0..8 {
            let answer = signing_review_json(&encoded(request.to_string().as_bytes(), &chain));
            let Some(fetch) = answer["fetch"].as_array() else { return answer };
            chain.extend(fetch.iter().map(|address| (from_base58(address.as_str().unwrap()).unwrap(), None)));
        }

        panic!("the review asks for accounts without end")
    }

    /// The relay answer for `transaction` after every account that it asks for and `chain` does not
    /// hold reads as absent.
    fn relay(&self, transaction: &Transaction, extra: &[(Address, Option<Account>)]) -> Value {
        let message = WireMessage::compile(transaction, Hash::default(), MessageVersion::V1, &[]).unwrap();
        let request = json!({
            "cluster": CLUSTER.name(),
            "wallet": self.request["wallet"],
            "message": base64::engine::general_purpose::STANDARD.encode(message.bytes()),
        });
        let mut chain: Vec<_> = extra.iter().cloned().chain(self.chain.iter().cloned()).collect();
        for _ in 0..4 {
            let answer = crate::relay::vector_relay_json_answer(&encoded(request.to_string().as_bytes(), &chain));
            let Some(fetch) = answer["fetch"].as_array() else { return answer };
            chain.extend(fetch.iter().map(|address| (from_base58(address.as_str().unwrap()).unwrap(), None)));
        }

        panic!("the relay asks for accounts without end")
    }

    /// The transaction that `submit` builds with `inline` after the data and a bound message account.
    fn submitted(&self, inline: &[u8]) -> Transaction {
        let mut submitted = self.call.signed_transaction(inline).unwrap();
        submitted.budget = Budget::MAXIMUM;
        submitted.instructions[0].accounts[1].address = Address([7; 32]);

        submitted
    }
}

#[test]
fn a_vector_text_that_says_the_request_passes() {
    let fixture = Fixture::new();
    let answer = fixture.review(&fixture.request);
    let text = answer["reviewed"]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));

    assert_eq!(text, fixture.request["text"]);
    let rent = format!("\n\nRent: up to 0.00203928 SOL from {}\nValid: ", base58(&fixture.system));
    assert!(text.contains(&rent), "{text}");
    assert!(text.contains("\nValid: until 20:01:00 UTC\nNetwork: localnet\nNonce: "), "{text}");
    assert_eq!(answer["reviewed"]["serviceChosen"]["relayLamports"], Value::Null);
}

#[test]
fn the_steps_of_a_bundle_review_as_one_text() {
    let fixture = Fixture::with_steps(2);
    let answer = fixture.review(&fixture.request);
    let text = answer["reviewed"]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));

    assert!(text.starts_with("1. solana.org/system.token.transfer@1.0.3\n   transfer "), "{text}");
    assert!(text.contains("\n2. solana.org/system.token.transfer@1.0.3\n   transfer "), "{text}");
    assert_eq!(text, fixture.request["text"]);
    let single = Fixture::new();
    let promises = |answer: &Value| {
        answer["reviewed"]["guarantees"]
            .as_array()
            .map(|steps| steps.iter().map(|step| step.as_array().map(Vec::len)).collect::<Vec<_>>())
    };
    let one = promises(&single.review(&single.request)).unwrap_or_default();
    assert_eq!(one.len(), 1, "{answer}");
    assert_eq!(promises(&answer), Some([one.clone(), one].concat()), "{answer}");

    let mut fewer = fixture.request.clone();
    fewer["plan"]["intents"] = json!([requested(fixture.system)]);
    assert_eq!(fixture.review(&fewer)["error"]["code"], "signingReview");

    let mut other = fixture.request.clone();
    other["plan"]["intents"][1]["inputs"]["amount"] = json!({ "decimal": "1.6" });
    assert_eq!(fixture.review(&other)["error"]["code"], "signingReview");
}

#[test]
fn a_bundle_reviews_with_one_relay_line_before_the_window() {
    let relay = NonZeroU64::new(1_000);
    let fixture = Fixture::with_relay(2, relay);
    let answer = fixture.review(&fixture.request);
    let text = answer["reviewed"]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));

    assert_eq!(text, fixture.request["text"]);
    assert_eq!(text.matches("\nRelay: ").count(), 1, "{text}");
    assert!(text.contains(&format!("\nRelay: 0.000001 SOL to {}\nValid: ", base58(&FEE_PAYER))), "{text}");
    assert_eq!(answer["reviewed"]["serviceChosen"]["relayLamports"], "1000");

    let mut unpaid = fixture.request.clone();
    unpaid["relay"] = json!(false);
    assert_eq!(fixture.review(&unpaid)["error"]["code"], "signingReview");
}

/// The registry returns the text that it renders from the `execute`, and the verifier checks the
/// owner's signature over it. `Verify` holds no text, so the review renders it from the `execute`
/// and refuses a text from the service that differs.
#[test]
fn a_service_text_that_differs_from_the_rendered_text_fails() {
    let fixture = Fixture::new();
    let verify = &fixture.call.transaction.instructions[0];
    assert!(!verify.data.windows(3).any(|window| window == b"1.5"));
    let mut request = fixture.request.clone();
    request["text"] = json!(request["text"].as_str().unwrap().replace("1.5 SOL", "1.6 SOL"));

    let answer = fixture.review(&request);
    assert!(answer["error"]["message"].as_str().unwrap().contains("differs"), "{answer}");
}

#[test]
fn a_vector_text_or_request_that_differs_fails() {
    let fixture = Fixture::new();
    let other = base58(&Address([15; 32]));
    let changes: [&[(&str, Value)]; 9] = [
        &[("/plan/intents/0/inputs/amount", json!({ "decimal": "1.6" }))],
        &[("/plan/intents/0/inputs/to", json!(other))],
        &[("/plan/intents/0/inputs/mint", json!(other)), ("/plan/intents/0/inputs/amount", json!("1500000000"))],
        &[("/cluster", json!("devnet"))],
        &[("/cluster", json!("mainnet"))],
        &[("/wallet", json!(other))],
        &[("/signer", json!(other))],
        &[("/plan/payers/fee", json!(other))],
        &[("/relay", json!(true))],
    ];

    for change in changes {
        let mut changed = fixture.request.clone();
        for (pointer, value) in change {
            *changed.pointer_mut(pointer).unwrap() = value.clone();
        }

        let answer = fixture.review(&changed);
        assert_eq!(answer["error"]["code"], "signingReview", "{change:?}: {answer}");
    }

    let mut changed = fixture.request.clone();
    let text = changed["text"].as_str().unwrap().replace("1.5 SOL", "1.6 SOL");
    changed["text"] = json!(text);

    assert_eq!(fixture.review(&changed)["error"]["code"], "signingReview");
}

/// The transaction that `submit` builds for the reviewed text has the review's commitment and the
/// owner's signature. An appended instruction changes the commitment.
#[test]
fn a_submitted_transaction_has_the_commitment_of_its_review() {
    let fixture = Fixture::new();
    let reviewed = fixture.review(&fixture.request);
    let signature = [6; 64];
    let mut submitted = fixture.submitted(&signature);

    let answer = fixture.relay(&submitted, &[])["relay"].clone();
    assert_eq!(answer["commitment"], reviewed["reviewed"]["commitment"], "{reviewed}");
    assert_eq!(answer["signature"], bs58::encode(signature).into_string());
    assert_eq!((&answer["coSigners"], &answer["signatureBuffer"]), (&json!([]), &Value::Null));

    submitted.instructions.push(Instruction { program: Address([9; 32]), accounts: Vec::new(), data: vec![] });
    assert_ne!(fixture.relay(&submitted, &[])["relay"]["commitment"], reviewed["reviewed"]["commitment"]);
}

/// The 2,420 bytes after the data are the signature of an inline ML-DSA-44 call.
#[test]
fn an_inline_mldsa44_relay_has_the_commitment_of_its_review() {
    let fixture = Fixture::mldsa44(SignatureSlot::Inline);
    let reviewed = fixture.review(&fixture.request);
    let signature = [6; ML_DSA_44_SIGNATURE];
    let answer = fixture.relay(&fixture.submitted(&signature), &[])["relay"].clone();

    assert_eq!(answer["commitment"], reviewed["reviewed"]["commitment"], "{answer}");
    assert_eq!(answer["signature"], bs58::encode(signature).into_string());
}

/// The data of the buffer is the signature of a buffered call. The relay reads it from the chain, and
/// an account that is no buffer leaves no signature.
#[test]
fn a_buffered_mldsa44_relay_reads_its_signature_from_the_buffer() {
    let programs = VectorPrograms::for_cluster(CLUSTER);
    let fixture = Fixture::mldsa44(SignatureSlot::Buffer { writer: FEE_PAYER });
    let reviewed = fixture.review(&fixture.request);
    let buffer = signature_buffer(&programs.mldsa44, &FEE_PAYER).unwrap();
    let held = |owner: Address, data: Vec<u8>| [(buffer, Some(Account { owner, lamports: 1, data }))];
    let submitted = fixture.submitted(&[]);

    let answer = fixture.relay(&submitted, &held(programs.mldsa44, vec![6; ML_DSA_44_SIGNATURE]))["relay"].clone();
    assert_eq!(answer["commitment"], reviewed["reviewed"]["commitment"], "{answer}");
    assert_eq!(answer["signature"], bs58::encode([6; ML_DSA_44_SIGNATURE]).into_string());
    assert_eq!(answer["signatureBuffer"], base58(&buffer));

    for slot in [held(programs.core, vec![6; ML_DSA_44_SIGNATURE]), held(programs.mldsa44, vec![6; 64])] {
        assert_eq!(fixture.relay(&submitted, &slot)["error"]["code"], "vectorRelay");
    }
}

/// The relay reads the scheme from the wallet that the page names, never from the transaction.
#[test]
fn a_relay_refuses_a_transaction_of_another_wallet() {
    let fixture = Fixture::new();
    let mut other = fixture.request.clone();
    other["wallet"] = json!(base58(&RECIPIENT));
    let relayed = Fixture { request: other, ..Fixture::new() };

    assert_eq!(relayed.relay(&fixture.submitted(&[6; 64]), &[])["error"]["code"], "vectorRelay");
}

/// A relayed text names the buffer of the page's payer, which the review takes as `signatureWriter`.
#[test]
fn a_relayed_mldsa44_review_takes_only_the_buffer_of_its_writer() {
    let writer = Address([42; 32]);
    let mut fixture = Fixture::mldsa44(SignatureSlot::Buffer { writer });
    fixture.request["relay"] = json!(true);
    fixture.request["plan"] = json!({ "intents": fixture.request["plan"]["intents"] });
    let review = |writer: Option<Address>| {
        let mut request = fixture.request.clone();
        request["signatureWriter"] = writer.as_ref().map_or(Value::Null, |writer| json!(base58(writer)));

        fixture.review(&request)
    };

    let refusal = |answer: Value| answer["error"]["message"].as_str().unwrap_or_default().to_owned();
    assert!(refusal(review(Some(FEE_PAYER))).contains("signature buffer"));
    assert!(refusal(review(None)).contains("signature buffer"));
    assert!(!refusal(review(Some(writer))).contains("signature buffer"));
}

/// An ML-DSA-44 owner's signature is inline in `Verify`, or in the signature buffer of the fee payer.
/// The review reads both, and the commitment of the unsigned form names the buffer only when it is used.
#[test]
fn an_mldsa44_text_reviews_with_its_signature_inline_or_in_the_buffer() {
    for slot in [SignatureSlot::Inline, SignatureSlot::Buffer { writer: FEE_PAYER }] {
        let fixture = Fixture::mldsa44(slot);
        let reviewed = fixture.review(&fixture.request);

        assert!(reviewed["error"].is_null(), "{slot:?}: {reviewed}");
        assert!(reviewed["reviewed"]["commitment"].is_string(), "{slot:?}: {reviewed}");
    }
}

#[test]
fn an_mldsa44_text_refuses_the_buffer_of_another_writer() {
    let mut fixture = Fixture::mldsa44(SignatureSlot::Buffer { writer: FEE_PAYER });
    fixture.call.transaction.instructions[0].accounts[4].address = Address([99; 32]);
    fixture.message =
        WireMessage::compile(&fixture.call.transaction, Hash::default(), MessageVersion::V1, &[]).unwrap();
    let reviewed = fixture.review(&fixture.request);

    assert!(reviewed["error"]["message"].as_str().unwrap().contains("signature buffer"), "{reviewed}");
}
