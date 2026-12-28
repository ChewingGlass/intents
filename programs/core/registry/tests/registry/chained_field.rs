//! An input that reads a measured field of an earlier step: the value that `test-builder`'s
//! `record_v1` leaves in the authority's record. Nothing in the text bounds the value, so a field
//! that is the maximum of an outflow spends what the record holds.

use anchor_lang::{Address, Discriminator};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_compiler::Catalog;
use intents_planner::{AccountMeta, ChainedMeasurement, Instruction, Plan};
use intents_program_testing::{definitions, prepare_answering, Documents};
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::wire::DocumentKind;
use intents_spec::{AccountRole, Implementation, Measurement, MeasurementV1};
use registry::RegistryError;

use crate::chained::{failed_applies, reads, with_chain, with_stated_chain, with_zero, SPEND, SPEND_SOL};
use crate::fixture::{DocumentTarget, Organization};
use crate::intents::{catalog, report, spec_address};
use crate::svm::{failure, funded, lamports, send_plan, svm, Failure, SOL};

const NATIVE: Address = Address::new_from_array([0; 32]);
const RECORD: &str = "test-record";

/// The value that `record_v1` writes in each test unless it says otherwise.
const RECORDED: u64 = 70;

/// The measured outputs of `test.record`, in order.
mod output {
    pub const RECORDED: u8 = 0;
    pub const WIDE: u8 = 1;
    pub const PAST_THE_END: u8 = 2;
    pub const OTHER_OWNER: u8 = 3;
    pub const READ_ONLY: u8 = 4;
}

/// The positions of the inputs that the tests chain.
mod input {
    pub const TRANSFER_AMOUNT: u8 = 3;
    pub const SPEND_AMOUNT: u8 = 4;
    pub const SPEND_NOTE: u8 = 5;
}

const RECORD_INTERFACE: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "chewing.glass/test.record",
  "version": "1.0.0",
  "inputs": [
    { "name": "authority", "type": "address", "signer": true },
    { "name": "value", "type": "u64" }
  ],
  "outputs": [],
  "display": "record {inputs.value} as {inputs.authority}",
  "measuredOutputs": [
    { "name": "recorded", "type": "u64" },
    { "name": "wide", "type": "u128" },
    { "name": "pastTheEnd", "type": "u64" },
    { "name": "otherOwner", "type": "u64" },
    { "name": "readOnly", "type": "u64" }
  ]
}"#;

/// The static implementation of `test.record`. The record holds the account discriminator, then
/// `value` and 8 spare bytes, so `wide` reads both and `pastTheEnd` starts where the data ends.
fn record_implementation() -> String {
    let program = test_builder::ID;
    let discriminator = test_builder::Record::DISCRIMINATOR.len();
    let instruction: String =
        test_builder::instruction::RecordV1::DISCRIMINATOR.iter().map(|byte| format!("{byte:02x}")).collect();
    let field = |account: &str, owner: &str, offset: usize| {
        format!(r#"{{ "field": {{ "account": "{{accounts.{account}}}", "owner": "{owner}", "offset": "{offset}" }} }}"#)
    };
    let program_text = program.to_string();
    let system = "11111111111111111111111111111111";

    format!(
        r#"{{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/{RECORD}",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/test.record@^1",
  "message": "record {{inputs.value}} as {{inputs.authority}}",
  "recipe": {{
    "kind": "static",
    "accounts": [
      {{ "name": "authority", "address": "{{inputs.authority}}", "signer": true }},
      {{
        "name": "record",
        "writable": true,
        "address": {{
          "pda": {{
            "program": "{program_text}",
            "seeds": [
              {{ "value": "record", "encoding": "utf8" }},
              {{ "value": "{{inputs.authority}}", "encoding": "address" }}
            ]
          }}
        }}
      }}
    ],
    "instructions": [
      {{
        "program": "{program_text}",
        "accounts": ["authority", "record"],
        "data": [
          {{ "value": "{instruction}", "encoding": "hex" }},
          {{ "value": "{{inputs.value}}", "encoding": "u64le" }}
        ]
      }}
    ]
  }},
  "measured": {{
    "recorded": {recorded},
    "wide": {wide},
    "pastTheEnd": {past},
    "otherOwner": {other},
    "readOnly": {read_only}
  }},
  "postConditions": [{{ "invokesOnly": ["{program_text}"] }}]
}}"#,
        recorded = field("record", &program_text, discriminator),
        wide = field("record", &program_text, discriminator),
        past = field("record", &program_text, discriminator.saturating_add(16)),
        other = field("record", system, discriminator),
        read_only = field("authority", system, 0),
    )
}

struct Records {
    svm: LiteSVM,
    organization: Organization,
    catalog: Catalog,
    fee_payer: Keypair,
    owner: Keypair,
    to: Address,
}

impl Records {
    /// The owner holds 10 SOL and an empty record.
    fn new() -> Result<Self, Failure> {
        let mut svm = svm()?;
        let organization = Organization::create(&mut svm, "chewing.glass")?;
        let catalog = catalog(&organization);
        let [fee_payer, owner] = [(); 2].map(|()| funded(&mut svm, 10 * SOL));
        let (fee_payer, owner) = (fee_payer?, owner?);
        let to = funded(&mut svm, SOL)?.pubkey();

        let mut records = Self { svm, organization, catalog, fee_payer, owner, to };
        records.create_record()?;
        records.publish(RECORD_INTERFACE, &[&record_implementation()])?;
        records.publish(SPEND, &[SPEND_SOL])?;
        records.publish(definitions::TOKEN_TRANSFER, &[definitions::SYSTEM_TRANSFER])?;

        Ok(records)
    }

    fn record_address(&self) -> Address {
        let owner = self.owner.pubkey();
        let seeds: [&[u8]; 2] = [test_builder::RECORD_SEED, owner.as_ref()];

        Address::find_program_address(&seeds, &test_builder::ID).0
    }

    fn create_record(&mut self) -> Result<(), Failure> {
        let data = [test_builder::Record::DISCRIMINATOR, &[0; 16]].concat();
        let lamports = self.svm.minimum_balance_for_rent_exemption(data.len());
        let account = solana_account::Account { lamports, data, owner: test_builder::ID, ..Default::default() };

        self.svm.set_account(self.record_address(), account).map_err(|error| failure(format!("{error:?}")))
    }

    fn compile_implementation(&mut self, implementation: &str) -> Result<Vec<u8>, Failure> {
        Ok(self.catalog.compile_implementation(implementation).map_err(report)?.bytes.clone())
    }

    fn publish(&mut self, interface: &str, implementations: &[&str]) -> Result<(), Failure> {
        let compiled = self.catalog.compile_interface(interface).map_err(report)?;
        let (name, document) = (compiled.id.name.clone(), compiled.bytes.clone());
        let interface_index = self.organization.index(DocumentKind::Interface, &name);
        self.organization.publish_head(&mut self.svm, &name, &document)?;

        for implementation in implementations {
            let compiled = self.catalog.compile_implementation(implementation).map_err(report)?;
            let (name, document) = (compiled.id.name.clone(), compiled.bytes.clone());
            self.organization.publish(&mut self.svm, &name, &document, Some(interface_index))?;
            let index = self.organization.index(DocumentKind::Implementation, &name);
            let approval = self.organization.approval(&interface_index, &index);
            self.organization.approve(&mut self.svm, &approval, &DocumentTarget::of(&document)?.version)?;
        }

        Ok(())
    }

    fn documents(&self, interface: &str, implementation: &str, inputs: &str) -> Result<Documents, Failure> {
        let text = format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/{interface}@^1",
                "implementation": "chewing.glass/{implementation}@^1", "inputs": {inputs} }}"#
        );

        Ok(Documents::from_compiled(self.catalog.compile_intent(&text).map_err(report)?, &self.fee_payer.pubkey()))
    }

    fn record(&self, value: u64) -> Result<Documents, Failure> {
        let inputs = format!(r#"{{ "authority": "{}", "value": "{value}" }}"#, self.owner.pubkey());

        self.documents("test.record", RECORD, &inputs)
    }

    fn transfer_sol(&self, amount: u64) -> Result<Documents, Failure> {
        let inputs = format!(
            r#"{{ "from": "{}", "to": "{}", "mint": "{NATIVE}", "amount": "{amount}" }}"#,
            self.owner.pubkey(),
            self.to
        );

        self.documents("token.transfer", "system.token.transfer", &inputs)
    }

    fn spend(&self, amount: u64) -> Result<Documents, Failure> {
        let inputs = format!(
            r#"{{ "owner": "{}", "to": "{}", "mint": "{NATIVE}", "second": "{NATIVE}", "amount": "{amount}",
                  "note": "{amount}" }}"#,
            self.owner.pubkey(),
            self.to,
        );

        self.documents("test.spend", "test-spend-sol", &inputs)
    }

    fn plan(&self, intents: &[&Documents]) -> Result<Plan, Failure> {
        prepare_answering(&self.svm, intents, Vec::new()).map_err(|error| failure(error.to_string()))
    }

    /// A record of [`RECORDED`], then `sink` with `references`.
    fn chained(&self, sink: &Documents, references: &[ChainedInputV1]) -> Result<Plan, Failure> {
        with_chain(&self.plan(&[&self.record(RECORDED)?, sink])?, 1, references)
    }

    fn send(&mut self, plan: &Plan) -> Result<u64, Failure> {
        let signers = [&self.fee_payer, &self.owner];

        send_plan(&mut self.svm, plan, &signers).map(|sent| sent.compute_units_consumed)
    }

    fn assert_refused(&mut self, plan: &Plan, error: RegistryError) -> Failure {
        let expected = anchor_lang::Error::from(error);
        let failed = self.send(plan).err().unwrap_or_else(|| failure("the plan landed".into()));
        assert!(failed.error.contains(&format!(", {expected:?})")), "expected {expected:?}, got `{failed}`");

        failed
    }
}

fn record_instruction(authority: &Address, record: &Address, value: u64) -> Instruction {
    let account = |address: &Address, role| AccountMeta { address: spec_address(address), role };

    Instruction {
        program: spec_address(&test_builder::ID),
        accounts: vec![account(authority, AccountRole::ReadonlySigner), account(record, AccountRole::Writable)],
        data: [test_builder::instruction::RecordV1::DISCRIMINATOR, &value.to_le_bytes()].concat(),
    }
}

/// The transfer's `amount` is the maximum of its outflow, and the outflow is the recorded value.
#[test]
fn a_field_that_bounds_an_outflow_spends_the_recorded_value() {
    let mut records = Records::new().unwrap();
    let to = lamports(&records.svm, &records.to);
    let sink = records.transfer_sol(50).unwrap();
    let plan = records.chained(&sink, &[reads(input::TRANSFER_AMOUNT, 0, output::RECORDED)]).unwrap();

    records.send(&plan).unwrap();

    assert_eq!(lamports(&records.svm, &records.to), to + RECORDED);
}

/// Both inputs read one field. `note` bounds no spend.
#[test]
fn two_inputs_read_one_field() {
    let mut records = Records::new().unwrap();
    let to = lamports(&records.svm, &records.to);
    let sink = records.spend(60).unwrap();
    let both = [reads(input::SPEND_AMOUNT, 0, output::RECORDED), reads(input::SPEND_NOTE, 0, output::RECORDED)];

    records.send(&records.chained(&sink, &both).unwrap()).unwrap();

    assert_eq!(lamports(&records.svm, &records.to), to + RECORDED);
}

/// A field can be zero, and a transfer of zero lands.
#[test]
fn a_field_of_zero_feeds_a_chain() {
    let mut records = Records::new().unwrap();
    let to = lamports(&records.svm, &records.to);
    let sink = records.transfer_sol(50).unwrap();
    let plan = records.plan(&[&records.record(0).unwrap(), &sink]).unwrap();

    records.send(&with_chain(&plan, 1, &[reads(input::TRANSFER_AMOUNT, 0, output::RECORDED)]).unwrap()).unwrap();

    assert_eq!(lamports(&records.svm, &records.to), to);
}

/// The spender's `applies` refuses a note of zero, so `execute` refuses a recorded zero.
#[test]
fn a_check_of_the_reader_holds_at_the_recorded_value() {
    let mut records = Records::new().unwrap();
    let sink = records.spend(60).unwrap();
    let plan = records.plan(&[&records.record(0).unwrap(), &sink]).unwrap();
    let chained = with_chain(&plan, 1, &[reads(input::SPEND_NOTE, 0, output::RECORDED)]).unwrap();

    let failed = records.send(&chained).unwrap_err();

    assert!(failed_applies(&failed), "{failed}");
}

/// The text prints no stated value, so an intent that states one is refused.
#[test]
fn a_stated_value_is_refused() {
    let mut records = Records::new().unwrap();
    let plan = records.plan(&[&records.record(RECORDED).unwrap(), &records.transfer_sol(50).unwrap()]).unwrap();
    let stated = with_stated_chain(&plan, 1, &[reads(input::TRANSFER_AMOUNT, 0, output::RECORDED)]).unwrap();

    records.assert_refused(&stated, RegistryError::ChainInputInvalid);
}

#[test]
fn a_field_needs_its_owner_its_bytes_and_a_write() {
    let mut records = Records::new().unwrap();
    let sink = records.spend(60).unwrap();

    for (output, logged) in
        [(output::OTHER_OWNER, "WrongOwner"), (output::PAST_THE_END, "ShortData"), (output::READ_ONLY, "")]
    {
        let plan = records.chained(&sink, &[reads(input::SPEND_NOTE, 0, output)]).unwrap();
        let failed = records.assert_refused(&plan, RegistryError::ChainSourceUnmeasured);

        assert!(failed.logs.iter().any(|line| line.contains(logged)), "output {output}: {failed}");
    }
}

/// `wide` is a `u128`, and no input of the spender is one.
#[test]
fn a_wider_field_does_not_fit_a_narrower_input() {
    let mut records = Records::new().unwrap();
    let plan = records.chained(&records.spend(60).unwrap(), &[reads(input::SPEND_NOTE, 0, output::WIDE)]).unwrap();

    records.assert_refused(&plan, RegistryError::ChainInputInvalid);
}

/// An instruction before `execute` writes 999 to the record. The value is the field after the
/// source step, so the chain reads what the step wrote.
#[test]
fn the_value_is_the_field_after_the_source_step() {
    let mut records = Records::new().unwrap();
    let to = lamports(&records.svm, &records.to);
    let sink = records.transfer_sol(50).unwrap();
    let mut plan = records.chained(&sink, &[reads(input::TRANSFER_AMOUNT, 0, output::RECORDED)]).unwrap();
    let earlier = record_instruction(&records.owner.pubkey(), &records.record_address(), 999);
    plan.transaction.instructions.insert(0, earlier);

    records.send(&plan).unwrap();

    assert_eq!(lamports(&records.svm, &records.to), to + RECORDED);
}

/// The planner reads the field from its simulation. The text names the field and no number.
#[test]
fn the_planner_estimates_a_field_and_the_text_names_it() {
    let mut records = Records::new().unwrap();
    let to = lamports(&records.svm, &records.to);
    let mut sink = records.transfer_sol(50).unwrap();
    sink.chained = vec![reads(input::TRANSFER_AMOUNT, 0, output::RECORDED)];
    sink.intent = with_zero(&sink.intent, &sink.chained).unwrap();
    let planned = records.plan(&[&records.record(RECORDED).unwrap(), &sink]).unwrap();
    let chained = &planned.intents[1].chained[0];

    assert_eq!((chained.estimate, chained.measurement, chained.spends), (70, ChainedMeasurement::Field, true));
    assert_eq!(chained.mint, None);
    assert!(planned.message.contains("transfer {step 1 recorded} SOL from"), "{}", planned.message);
    assert!(planned.intents[1]
        .guarantees
        .iter()
        .any(|line| line.starts_with("At most the SOL of {step 1 recorded} leaves")));

    records.send(&planned).unwrap();
    assert_eq!(lamports(&records.svm, &records.to), to + RECORDED);
}

/// `publish` refuses a field of a recipe that the registry does not build again. The compiler
/// refuses it too, so the test changes a balance measurement of a remote implementation to a field.
#[test]
fn publish_refuses_a_field_of_a_remote_source() {
    let mut records = Records::new().unwrap();
    let remote = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/test-remote-record",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/test.record@^1",
  "message": "record {inputs.value} as {inputs.authority}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/record", "returns": "instructions" },
  "measured": { "recorded": { "delta": { "owner": "{inputs.authority}", "mint": "11111111111111111111111111111111" } } },
  "postConditions": [{ "invokesOnly": ["11111111111111111111111111111111"] }]
}"#;
    let balance = records.compile_implementation(remote).unwrap();
    let measured = Implementation::parse(&balance).unwrap().implementation_measured_outputs().unwrap()[0];
    let field = MeasurementV1::new(
        measured.output,
        Measurement::field(intents_spec::Index::new(0), intents_spec::Index::new(0), 0),
    );
    let (from, to) = (bytemuck::bytes_of(&measured), bytemuck::bytes_of(&field));
    let at = balance.windows(from.len()).position(|bytes| bytes == from).unwrap();
    let mut patched = balance.clone();
    patched[at..at + from.len()].copy_from_slice(to);

    let interface = records.organization.index(DocumentKind::Interface, "test.record");
    let refused = records.organization.publish(&mut records.svm, "test-remote-record", &patched, Some(interface));
    assert!(refused.is_err());
    records.organization.publish(&mut records.svm, "test-remote-record", &balance, Some(interface)).unwrap();
}

/// The compute that a chain from a field adds to the same two steps. `chained.rs` measures a chain
/// from a balance increase the same way.
#[test]
fn measure_a_chained_field_step() {
    let mut records = Records::new().unwrap();
    let sink = records.transfer_sol(50).unwrap();
    let field = records.chained(&sink, &[reads(input::TRANSFER_AMOUNT, 0, output::RECORDED)]).unwrap();
    let unchained = records.plan(&[&records.record(RECORDED).unwrap(), &sink]).unwrap();

    let chained_units = records.send(&field).unwrap();
    let unchained_units = records.send(&unchained).unwrap();

    println!("MEASURE chained field: {chained_units} CU, {unchained_units} CU with the same steps unchained");
}
