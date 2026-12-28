//! Each JSON document that the client writes, pinned to a recorded fixture. The service and the
//! TypeScript packages read these bytes, so a change to a wire type must change a fixture.

use intents_planner::{
    AccountMeta, Budget, ChainedAmount, ChainedMeasurement, Digests, FrozenTransaction, InputValue, Instruction,
    KeptOutput, MeasuredOutputMint, Plan, PlannedIntent, PlannedLabels, ProviderSignature, RemoteCall, RemoteInput,
    RequiredSignature, ShieldedCircuit, ShieldedLeg, ShieldedNote, ShieldedSpend, SignerRole, Transaction,
};
use intents_render::{MessagePart, PayerNames};
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::wire::{DocumentIdV1, PodU16, SemverV1};
use intents_spec::{AccountRole, Address, Index, IntentVersions, ShieldedProtocol};

use intents_planner::wire::{PlanJson, SpendJson};

use crate::{json, remote, Blockhash, Compiled, MessageVersion, Prepared, WireMessage};

fn instruction() -> Instruction {
    let accounts = vec![
        AccountMeta { address: Address([1; 32]), role: AccountRole::WritableSigner },
        AccountMeta { address: Address([2; 32]), role: AccountRole::Readonly },
    ];

    Instruction { program: Address([3; 32]), accounts, data: vec![9, 8, 7] }
}

fn intent() -> PlannedIntent {
    let part = MessagePart {
        implementation: "Transfer".into(),
        outcome: "Send 1 USDC".into(),
        details: String::new(),
        payers: PayerNames::default(),
    };
    let chained = ChainedAmount {
        reference: ChainedInputV1 { input: Index::new(2), step: Index::new(0), output: Index::new(1) },
        input: "amount".into(),
        output: "received".into(),
        mint: Some(Address([5; 32])),
        estimate: 42,
        measurement: ChainedMeasurement::Increase,
        spends: true,
    };

    PlannedIntent {
        intent: vec![1, 2, 3],
        versions: IntentVersions { interface: Address([8; 32]), implementation: Address([9; 32]) },
        chained: vec![chained],
        part,
        message_accounts: Vec::new(),
        input_accounts: Vec::new(),
        display: "Send 1 USDC".into(),
        guarantees: vec!["receives at least 1 USDC".into()],
        digests: Digests { interface: [0xab; 32], implementation: [0xcd; 32] },
        builder: Some(Address([6; 32])),
        outputs: vec![4, 5],
        builder_simulations: 2,
        verify: Some(1),
        span: 0..2,
        built: Vec::new(),
        direct: None,
        labels: Some(PlannedLabels { book: Address([7; 32]), hints: vec![PodU16::new(3)], owner_label: None }),
        signer_inputs: Vec::new(),
        kept_outputs: vec![KeptOutput { name: "multisig".into(), kind: "multisig".into(), value: "x".into() }],
        measured_mints: vec![MeasuredOutputMint { output: "received".into(), mint: Address([5; 32]) }],
    }
}

fn plan() -> Plan {
    let transaction = Transaction {
        fee_payer: Address([1; 32]),
        instructions: vec![instruction()],
        budget: Budget { compute_unit_limit: 200_000, loaded_accounts_data_size_limit: 65_536, heap_size: 32_768 },
        priority_fee_lamports: 5_000,
    };

    Plan {
        message: "Send 1 USDC".into(),
        intents: vec![intent()],
        transaction,
        signatures: vec![
            RequiredSignature { address: Address([1; 32]), role: SignerRole::FeePayer },
            RequiredSignature { address: Address([2; 32]), role: SignerRole::Input("owner".into()) },
        ],
        units_consumed: 1_234,
        units_by_instruction: vec![Some(1_000), None],
        frozen: None,
    }
}

fn compiled(plan: &Plan) -> Prepared {
    let message = WireMessage::compile(&plan.transaction, Blockhash::default(), MessageVersion::V1, &[]).unwrap();

    Prepared { plan: plan.clone(), compiled: Some(Compiled { message, last_valid_block_height: Some(99) }) }
}

/// A provider's transaction: its plan holds the signatures, and no instructions.
fn frozen(plan: &Plan) -> Prepared {
    let mut plan = plan.clone();
    let message = WireMessage::compile(&plan.transaction, Blockhash::default(), MessageVersion::V1, &[]).unwrap();
    let signatures = vec![ProviderSignature { signer: Address([4; 32]), signature: [9; 64] }];
    plan.frozen = Some(FrozenTransaction {
        message: message.bytes().to_vec(),
        transaction: plan.transaction.clone(),
        lookup_tables: Vec::new(),
        signatures,
    });

    Prepared { plan, compiled: Some(Compiled { message, last_valid_block_height: None }) }
}

fn spend() -> ShieldedSpend {
    let version = SemverV1 { major: PodU16::new(1), minor: PodU16::new(2), patch: PodU16::new(3) };
    let circuit = ShieldedCircuit {
        id: DocumentIdV1 { publisher: Address([1; 32]), name_hash: [0; 32], version },
        name: "privacyRings.confidential".into(),
        proving_keys: [0xee; 32],
    };
    let leg = ShieldedLeg { account: Address([3; 32]), asset: Address([4; 32]), amount: 7 };

    ShieldedSpend {
        protocol: ShieldedProtocol::PrivacyRings,
        circuit,
        spender: Address([2; 32]),
        notes: vec![ShieldedNote { owner: Address([5; 32]), asset: Address([4; 32]), amount: 9, data: vec![0x0f] }],
        deposits: vec![leg.clone()],
        withdrawals: vec![leg],
    }
}

fn remote_call() -> RemoteCall {
    let inputs = vec![
        RemoteInput { name: "amount".into(), value: InputValue::Unsigned(10) },
        RemoteInput { name: "memo".into(), value: InputValue::Absent },
        RemoteInput { name: "to".into(), value: InputValue::Address(Address([8; 32])) },
        RemoteInput { name: "data".into(), value: InputValue::Bytes(vec![1, 0xff]) },
        RemoteInput { name: "flags".into(), value: InputValue::List(vec![InputValue::Bool(true)]) },
    ];

    RemoteCall {
        url: "https://example.com".into(),
        interface: "vault.deposit".into(),
        interface_version: "1.0.0".into(),
        implementation: "acme.xyz/acme.vault.deposit@1.0.0".into(),
        inputs,
        fee_payer: Address([1; 32]),
        rent_payer: Address([2; 32]),
        priority_fee_lamports: 5_000,
    }
}

fn presigned() -> Vec<ProviderSignature> {
    vec![ProviderSignature { signer: Address([4; 32]), signature: [9; 64] }]
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/src/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn pretty(value: &impl serde::Serialize) -> String {
    format!("{}\n", serde_json::to_string_pretty(value).unwrap())
}

/// The fixture reads into `T` and writes back the same bytes.
fn round_trips<T: serde::Serialize + serde::de::DeserializeOwned>(name: &str) {
    let text = fixture(name);

    assert_eq!(pretty(&serde_json::from_str::<T>(&text).unwrap()), text, "{name}");
}

#[test]
fn each_writer_writes_its_fixture() {
    let plan = plan();
    let request = serde_json::json!({ "spec": "intents@1", "kind": "plan" });
    let written = [
        ("plan.json", json::plan(&compiled(&plan), request.clone())),
        ("plan-provider.json", json::plan(&frozen(&plan), request.clone())),
        ("plan-instructions.json", json::plan(&Prepared { plan, compiled: None }, request)),
        ("instruction.json", json::instruction(&instruction())),
        ("spend.json", json::spend(&spend())),
        ("remote-request.json", remote::request_body(&remote_call())),
        ("remote-read-request.json", remote::read_request_body(&remote_call())),
        ("presigned.json", serde_json::json!(presigned())),
    ];

    written.iter().for_each(|(name, value)| assert_eq!(pretty(value), fixture(name), "{name}"));
}

#[test]
fn each_reader_reads_its_fixture_back_to_the_same_bytes() {
    round_trips::<PlanJson>("plan.json");
    round_trips::<PlanJson>("plan-provider.json");
    round_trips::<PlanJson>("plan-instructions.json");
    round_trips::<Instruction>("instruction.json");
    round_trips::<SpendJson>("spend.json");
    round_trips::<Vec<ProviderSignature>>("presigned.json");
}

#[test]
fn a_read_spend_is_the_written_spend() {
    let read: SpendJson = serde_json::from_str(&fixture("spend.json")).unwrap();
    let mut expected = spend();
    expected.circuit.id.name_hash = intents_registry_client::name_hash(&expected.circuit.name);

    assert_eq!(read.spend(), Some(expected));
    assert_eq!(remote::instruction(&json::instruction(&instruction())).unwrap(), instruction());
}
