//! `solana.org/pmp.program.setIdl` for a canonical metadata account, whose authority is the
//! program's upgrade authority.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{Plan, PlanError};
use intents_program_testing::{built, fixture_program, prepare, send, Documents};
use solana_address::Address;

const PROGRAM_BUILDER: &[u8] = include_bytes!("../../../target/deploy/program_builder.so");
const EXECUTABLE: &[u8] = include_bytes!("../../../target/deploy/test_builder.so");
const LOADER: Address = Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");
const PROGRAM_METADATA: Address = Address::from_str_const("ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S");
const SYSTEM: Address = Address::from_str_const("11111111111111111111111111111111");
const PROGRAM_TESTING: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../crates/testing/program-testing");
const INTERFACE: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/program/setIdl.json");
const IMPLEMENTATION: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/pmp/program/setIdl.json");
const RELEASE_INTERFACE: &str =
    include_str!("../../../../definitions/solana.org/compiled/interfaces/program/release.json");
const RELEASE: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/bpf/program/release.json");
const SOL: u64 = 1_000_000_000;
const HEADER_LEN: usize = 96;
const DATA_LENGTH: core::ops::Range<usize> = 87..91;
const SYSTEM_TRANSFER: u8 = 2;
const SET_DATA: u8 = 3;
const TRIM: u8 = 5;
/// The runtime's realloc limit for one top-level instruction.
const MAX_GROWTH: usize = 10_240;
/// The registry refuses a longer text (`MAX_CHECKED_TEXT_LEN`).
const MAX_TEXT_LEN: usize = 1_024;

struct Setup {
    svm: LiteSVM,
    signer: Keypair,
    authority: Address,
    program: Address,
    buffer: Address,
    metadata: Address,
}

/// A canonical metadata account with no authority of its own that holds `old`, a buffer that the
/// signer holds, and program data that names the signer and that `program_data_owner` owns.
fn setup(program_data_owner: Address) -> Result<Setup, String> {
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(program_builder::ID, PROGRAM_BUILDER).map_err(debug)?;
    let program_metadata = fixture_program(PROGRAM_TESTING, "program_metadata.so")?;
    svm.add_program(PROGRAM_METADATA, &program_metadata).map_err(debug)?;
    let signer = Keypair::new();
    let authority = signer.pubkey();
    svm.airdrop(&authority, SOL).map_err(debug)?;

    let program = Address::new_unique();
    svm.add_program(program, EXECUTABLE).map_err(debug)?;
    let (program_data, _) = Address::find_program_address(&[program.as_ref()], &LOADER);
    let loader_state = [&3u32.to_le_bytes()[..], &0u64.to_le_bytes(), &[1], authority.as_ref()].concat();
    set_account(&mut svm, program_data, program_data_owner, [loader_state, EXECUTABLE.to_vec()].concat())?;

    let seed = *b"idl\0\0\0\0\0\0\0\0\0\0\0\0\0";
    let (metadata, _) = Address::find_program_address(&[program.as_ref(), &seed], &PROGRAM_METADATA);
    let canonical = [&[2][..], program.as_ref(), &[0; 32], &[1, 1], &seed, &[1, 2, 1]].concat();
    set_account(&mut svm, metadata, PROGRAM_METADATA, [padded_header(canonical), b"old".to_vec()].concat())?;

    let buffer = Address::new_unique();
    let mut setup = Setup { svm, signer, authority, program, buffer, metadata };
    setup.write_buffer(b"new")?;

    Ok(setup)
}

impl Setup {
    /// The IDL set of the buffer, with `max_rent` lamports as the rent cap, or the default cap.
    fn set_idl(&self, max_rent: Option<u64>) -> Result<Documents, String> {
        let Self { authority, program, buffer, .. } = self;
        let inputs = format!(r#""authority": "{authority}", "program": "{program}", "buffer": "{buffer}""#);
        let intent = intent("program.setIdl@^1", "pmp.program.setIdl@^1", &inputs, max_rent);

        Ok(Documents::compile(&[INTERFACE], &[IMPLEMENTATION], &intent, authority)?.built_only())
    }

    /// A release of a new loader buffer and the IDL buffer.
    fn release(&mut self, max_rent: Option<u64>) -> Result<Documents, String> {
        let loader_buffer = Address::new_unique();
        let held = [&1u32.to_le_bytes()[..], &[1], self.authority.as_ref(), EXECUTABLE].concat();
        set_account(&mut self.svm, loader_buffer, LOADER, held)?;

        let Self { authority, program, buffer, .. } = self;
        let inputs = format!(
            r#""authority": "{authority}", "program": "{program}", "buffer": "{loader_buffer}", "idlBuffer": "{buffer}""#
        );
        let intent = intent("program.release@^2", "bpf.program.release@^2", &inputs, max_rent);

        Ok(Documents::compile(&[RELEASE_INTERFACE], &[RELEASE], &intent, authority)?.built_only())
    }

    fn write_buffer(&mut self, idl: &[u8]) -> Result<(), String> {
        let held = [&[1][..], &[0; 32], self.authority.as_ref()].concat();

        set_account(&mut self.svm, self.buffer, PROGRAM_METADATA, [padded_header(held), idl.to_vec()].concat())
    }

    fn add_metadata_lamports(&mut self, lamports: u64) -> Result<(), String> {
        let mut metadata = self.svm.get_account(&self.metadata).ok_or("no metadata account")?;
        metadata.lamports = metadata.lamports.checked_add(lamports).ok_or("too many lamports")?;

        self.svm.set_account(self.metadata, metadata).map_err(debug)
    }

    fn lamports(&self, address: &Address) -> u64 {
        self.svm.get_account(address).map_or(0, |account| account.lamports)
    }

    fn rent_of_idl(&self, idl_len: usize) -> u64 {
        self.svm.minimum_balance_for_rent_exemption(HEADER_LEN.saturating_add(idl_len))
    }

    /// The stored IDL, which the header's data length covers.
    fn stored_idl(&self) -> Result<Vec<u8>, String> {
        let stored = self.svm.get_account(&self.metadata).ok_or("no metadata account")?.data;
        let idl = stored.get(HEADER_LEN..).ok_or("no header")?;
        let idl_len = u32::try_from(idl.len()).map_err(debug)?;
        assert_eq!(stored.get(DATA_LENGTH), Some(&idl_len.to_le_bytes()[..]));

        Ok(idl.to_vec())
    }
}

fn intent(interface: &str, implementation: &str, inputs: &str, max_rent: Option<u64>) -> String {
    let max_rent = max_rent.map(|lamports| format!(r#", "maxRent": "{lamports}""#)).unwrap_or_default();

    format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/{interface}",
  "implementation": "solana.org/{implementation}",
  "inputs": {{ {inputs}{max_rent} }}
}}"#
    )
}

fn padded_header(mut fields: Vec<u8>) -> Vec<u8> {
    fields.resize(HEADER_LEN, 0);

    fields
}

fn set_account(svm: &mut LiteSVM, address: Address, owner: Address, data: Vec<u8>) -> Result<(), String> {
    let lamports = svm.minimum_balance_for_rent_exemption(data.len());
    let account = solana_account::Account { lamports, data, owner, executable: false, rent_epoch: 0 };

    svm.set_account(address, account).map_err(debug)
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}

/// The program and the first data byte of each System or Program Metadata instruction of the build.
fn calls(plan: &Plan) -> Vec<(Address, u8)> {
    built(plan)
        .iter()
        .map(|instruction| (Address::new_from_array(instruction.program.0), instruction.data.first().copied()))
        .filter(|(program, _)| *program == PROGRAM_METADATA || *program == SYSTEM)
        .map(|(program, first)| (program, first.unwrap_or_default()))
        .collect()
}

/// The plan of `documents`, whose text fits the registry's limit.
fn planned(setup: &Setup, documents: &Documents) -> Result<Plan, PlanError> {
    let plan = prepare(&setup.svm, documents)?;
    assert!(plan.message.len() <= MAX_TEXT_LEN, "{}: {}", plan.message.len(), plan.message);

    Ok(plan)
}

fn refused(setup: &Setup, documents: &Documents, code: &str) {
    let refused = prepare(&setup.svm, documents);

    assert!(matches!(&refused, Err(error) if error.to_string().contains(code)), "{refused:?}");
}

#[test]
fn the_upgrade_authority_sets_a_canonical_idl() {
    let setup = setup(LOADER).unwrap();

    let plan = planned(&setup, &setup.set_idl(None).unwrap()).unwrap();

    let rent = format!("pay at most 0.1 SOL of rent; spare rent goes to {}", setup.authority);
    assert!(plan.message.contains("json/utf8/zlib") && plan.message.contains(&rent), "{}", plan.message);
}

#[test]
fn program_data_that_the_loader_does_not_own_is_refused() {
    let setup = setup(Address::new_unique()).unwrap();

    let refused = prepare(&setup.svm, &setup.set_idl(None).unwrap());

    assert!(
        matches!(&refused, Err(PlanError::Simulation { error, .. }) if error.contains("InvalidAccountData")),
        "{refused:?}"
    );
}

/// The accounts struct types the buffer, so an account of another kind fails before the build.
#[test]
fn a_metadata_account_as_the_buffer_fails() {
    let mut setup = setup(LOADER).unwrap();
    let mut buffer = setup.svm.get_account(&setup.buffer).unwrap();
    buffer.data[0] = 2;
    setup.svm.set_account(setup.buffer, buffer).unwrap();

    let failed = prepare(&setup.svm, &setup.set_idl(None).unwrap());

    assert!(matches!(&failed, Err(PlanError::Simulation { .. })), "{failed:?}");
}

/// The program metadata program reads the buffer and does not write it, so the builder passes it
/// read-only. The vendored IDL marks it writable. An IDL of the same size needs no rent.
#[test]
fn the_set_copies_the_buffer_into_the_metadata_and_leaves_the_buffer() {
    let mut setup = setup(LOADER).unwrap();
    let buffer_before = setup.svm.get_account(&setup.buffer).unwrap();
    let metadata_lamports = setup.lamports(&setup.metadata);

    let plan = planned(&setup, &setup.set_idl(None).unwrap()).unwrap();
    send(&mut setup.svm, &plan, &[&setup.signer]).unwrap();

    assert_eq!(calls(&plan), [(PROGRAM_METADATA, SET_DATA)]);
    assert_eq!(setup.stored_idl().unwrap(), b"new");
    assert_eq!(setup.lamports(&setup.metadata), metadata_lamports);
    assert_eq!(setup.svm.get_account(&setup.buffer), Some(buffer_before));
}

/// `SetData` adds no lamports, so the rent payer adds the rent of the growth first. The authority
/// pays only the fee.
#[test]
fn the_rent_payer_pays_the_rent_of_a_larger_idl() {
    let mut setup = setup(LOADER).unwrap();
    let idl = vec![b'x'; 1_003];
    setup.write_buffer(&idl).unwrap();
    let rent_payer = Keypair::new();
    setup.svm.airdrop(&rent_payer.pubkey(), SOL).unwrap();
    let authority_before = setup.lamports(&setup.authority);

    let documents = setup.set_idl(None).unwrap().with_rent_payer(&rent_payer.pubkey());
    let plan = planned(&setup, &documents).unwrap();
    let sent = send(&mut setup.svm, &plan, &[&setup.signer, &rent_payer]).unwrap();

    let growth_rent = setup.rent_of_idl(idl.len()) - setup.rent_of_idl(3);
    assert_eq!(calls(&plan), [(SYSTEM, SYSTEM_TRANSFER), (PROGRAM_METADATA, SET_DATA)]);
    assert_eq!(setup.stored_idl().unwrap(), idl);
    assert_eq!(setup.lamports(&setup.metadata), setup.rent_of_idl(idl.len()));
    assert_eq!(SOL - setup.lamports(&rent_payer.pubkey()), growth_rent);
    assert_eq!(authority_before - setup.lamports(&setup.authority), sent.fee);
}

/// The lamports that the account holds above its rent pay part of the growth.
#[test]
fn spare_lamports_in_the_metadata_account_pay_part_of_the_growth() {
    let mut setup = setup(LOADER).unwrap();
    let idl = vec![b'x'; 1_003];
    setup.write_buffer(&idl).unwrap();
    let growth_rent = setup.rent_of_idl(idl.len()) - setup.rent_of_idl(3);
    setup.add_metadata_lamports(growth_rent - 1_000).unwrap();
    let authority_before = setup.lamports(&setup.authority);

    let plan = planned(&setup, &setup.set_idl(None).unwrap()).unwrap();
    let sent = send(&mut setup.svm, &plan, &[&setup.signer]).unwrap();

    assert_eq!(calls(&plan), [(SYSTEM, SYSTEM_TRANSFER), (PROGRAM_METADATA, SET_DATA)]);
    assert_eq!(setup.lamports(&setup.metadata), setup.rent_of_idl(idl.len()));
    assert_eq!(authority_before - setup.lamports(&setup.authority), sent.fee + 1_000);
}

/// `Trim` returns the rent of the bytes that the set removes to the authority.
#[test]
fn a_smaller_idl_returns_its_spare_rent_to_the_authority() {
    let mut setup = setup(LOADER).unwrap();
    setup.write_buffer(b"n").unwrap();
    let authority_before = setup.lamports(&setup.authority);

    let plan = planned(&setup, &setup.set_idl(None).unwrap()).unwrap();
    let sent = send(&mut setup.svm, &plan, &[&setup.signer]).unwrap();

    let returned = setup.rent_of_idl(3) - setup.rent_of_idl(1);
    assert_eq!(calls(&plan), [(PROGRAM_METADATA, SET_DATA), (PROGRAM_METADATA, TRIM)]);
    assert_eq!(setup.stored_idl().unwrap(), b"n");
    assert_eq!(setup.lamports(&setup.metadata), setup.rent_of_idl(1));
    assert_eq!(setup.lamports(&setup.authority) + sent.fee - authority_before, returned);
}

/// One transaction grows the account by the most that the runtime lets one top-level instruction add.
#[test]
fn the_largest_growth_fits_one_text() {
    let mut setup = setup(LOADER).unwrap();
    let idl = vec![b'x'; 3 + MAX_GROWTH];
    setup.write_buffer(&idl).unwrap();

    let plan = planned(&setup, &setup.set_idl(None).unwrap()).unwrap();
    send(&mut setup.svm, &plan, &[&setup.signer]).unwrap();

    assert_eq!(setup.stored_idl().unwrap(), idl);
}

#[test]
fn a_growth_past_the_realloc_limit_is_refused() {
    let mut setup = setup(LOADER).unwrap();
    setup.write_buffer(&vec![b'x'; 3 + MAX_GROWTH + 1]).unwrap();

    refused(&setup, &setup.set_idl(None).unwrap(), "idlGrowsTooMuch");
}

#[test]
fn rent_above_the_cap_is_refused() {
    let mut setup = setup(LOADER).unwrap();
    let idl = vec![b'x'; 1_003];
    setup.write_buffer(&idl).unwrap();
    let growth_rent = setup.rent_of_idl(idl.len()) - setup.rent_of_idl(3);

    refused(&setup, &setup.set_idl(Some(growth_rent - 1)).unwrap(), "rentAboveCap");
    planned(&setup, &setup.set_idl(Some(growth_rent)).unwrap()).unwrap();
}

/// `SetData` refuses an empty IDL with `InvalidDataLength`, so the builder refuses it first.
#[test]
fn an_empty_buffer_is_refused() {
    let mut setup = setup(LOADER).unwrap();
    setup.write_buffer(b"").unwrap();

    refused(&setup, &setup.set_idl(None).unwrap(), "emptyIdl");
}

/// A release takes the accounts of the upgrade first, then those of the IDL set.
#[test]
fn a_release_builds_the_upgrade_and_the_idl_set() {
    let mut setup = setup(LOADER).unwrap();
    let documents = setup.release(None).unwrap();

    let plan = planned(&setup, &documents).unwrap();

    assert!(plan.message.contains("json/utf8/zlib"), "{}", plan.message);
}

/// A release funds the growth of the IDL as the IDL set does, and refuses rent above its cap.
#[test]
fn a_release_pays_the_rent_of_a_larger_idl() {
    let mut setup = setup(LOADER).unwrap();
    let idl = vec![b'x'; 1_003];
    setup.write_buffer(&idl).unwrap();
    let growth_rent = setup.rent_of_idl(idl.len()) - setup.rent_of_idl(3);
    let below_the_rent = setup.release(Some(growth_rent - 1)).unwrap();
    refused(&setup, &below_the_rent, "rentAboveCap");

    // The loader refuses to upgrade a program in the slot that deployed it.
    setup.svm.warp_to_slot(1);
    let documents = setup.release(None).unwrap();
    let plan = planned(&setup, &documents).unwrap();
    send(&mut setup.svm, &plan, &[&setup.signer]).unwrap();

    assert!(calls(&plan).ends_with(&[(SYSTEM, SYSTEM_TRANSFER), (PROGRAM_METADATA, SET_DATA)]), "{:?}", calls(&plan));
    assert_eq!(setup.stored_idl().unwrap(), idl);
    assert_eq!(setup.lamports(&setup.metadata), setup.rent_of_idl(idl.len()));
}

#[test]
fn a_release_refuses_an_empty_idl_and_a_growth_past_the_realloc_limit() {
    let mut setup = setup(LOADER).unwrap();
    setup.write_buffer(b"").unwrap();
    let empty = setup.release(None).unwrap();
    refused(&setup, &empty, "emptyIdl");

    setup.write_buffer(&vec![b'x'; 3 + MAX_GROWTH + 1]).unwrap();
    let grown = setup.release(None).unwrap();
    refused(&setup, &grown, "idlGrowsTooMuch");
}
