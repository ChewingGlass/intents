//! Program administration. `solana.org/bpf.program.upgrade`: the upgrade authority swaps a program's
//! executable for a buffer's, and the message names the buffer's executable hash, which the builder
//! computes from the buffer, and the repository and the commit that the authority's verify record
//! names. `solana.org/pmp.program.setIdl`: the upgrade authority sets the program's IDL in the
//! program metadata program from a buffer, and the message names the SHA-256 of the stored bytes.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_program_testing::{prepare, Documents};

use crate::fixture::{Named, Organization};
use crate::intents::{catalog, intent_text, read, report};
use crate::svm::{failure, funded, send_plan, svm, Failure, SOL};

const PROGRAM_BUILDER: &[u8] = include_bytes!("../../../../target/deploy/program_builder.so");
const OLD_EXECUTABLE: &[u8] = include_bytes!("../../../../target/deploy/test_builder.so");
const NEW_EXECUTABLE: &[u8] = include_bytes!("../../../../target/deploy/test_transfer_hook.so");
const LOADER: &str = "BPFLoaderUpgradeab1e11111111111111111111111";
const VERIFY_PROGRAM: &str = "verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC";
const BUILD_PARAMS_DISCRIMINATOR: [u8; 8] = [0xce, 0x65, 0xc2, 0x88, 0x87, 0x71, 0x73, 0x0c];
/// A program data account holds its variant, its slot, and its authority before the executable.
const PROGRAM_DATA_HEADER: usize = 4 + 8 + 1 + 32;
const PROGRAM_METADATA: &str = "ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S";
/// A metadata account's header: the discriminator, the program, the authority, the mutable and
/// canonical flags, the seed, the encoding, the compression, the format, the data source, the data
/// length, and padding.
pub(crate) const METADATA_HEADER: usize = 96;
const IDL_SEED: [u8; 16] = *b"idl\0\0\0\0\0\0\0\0\0\0\0\0\0";
const OLD_IDL: &[u8] = br#"{"name":"example","version":"0.1.0"}"#;
const NEW_IDL: &[u8] = br#"{"name":"example","version":"0.2.0","instructions":[]}"#;
const REPOSITORY: &str = "https://github.com/solana-foundation/example";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn address(text: &str) -> Address {
    text.parse().unwrap_or_default()
}

fn account(svm: &LiteSVM, owner: &str, data: Vec<u8>) -> solana_account::Account {
    solana_account::Account {
        lamports: svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: address(owner),
        executable: false,
        rent_epoch: 0,
    }
}

/// The interfaces and implementations at 2.0.0, which take no spill, by the range that an intent names.
pub(crate) const UPGRADE: &str = "program.upgrade@^2";
pub(crate) const UPGRADE_IMPLEMENTATION: &str = "bpf.program.upgrade@^2";
pub(crate) const RELEASE: &str = "program.release@^2";
pub(crate) const RELEASE_IMPLEMENTATION: &str = "bpf.program.release@^3";

struct Setup {
    svm: LiteSVM,
    organization: Organization,
    authority: Keypair,
    release: Release,
}

/// Each interface with its implementation.
const DOCUMENTS: [(&str, &str); 3] = [
    ("program.upgrade", "bpf.program.upgrade"),
    ("program.setIdl", "pmp.program.setIdl"),
    ("program.release", "bpf.program.release"),
];

/// Every document of `DOCUMENTS`, compiled in order.
pub(crate) fn compiled(organization: &Organization) -> Result<intents_compiler::Catalog, Failure> {
    let mut catalog = catalog(organization);

    for (interface, implementation) in DOCUMENTS {
        catalog.compile_interface(&read(&format!("interfaces/{interface}"))?).map_err(report)?;
        catalog.compile_implementation(&read(&format!("implementations/{implementation}"))?).map_err(report)?;
    }

    Ok(catalog)
}

/// Publishes and approves each document of `DOCUMENTS`, and places the program builder and the
/// program metadata program.
pub(crate) fn publish_program_documents(svm: &mut LiteSVM, organization: &Organization) -> Result<(), Failure> {
    svm.add_program(program_builder::ID, PROGRAM_BUILDER).map_err(|error| failure(format!("{error:?}")))?;
    let metadata_binary = intents_program_testing::fixture_program(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../../crates/testing/program-testing"),
        "program_metadata.so",
    )
    .map_err(failure)?;
    svm.add_program(address(PROGRAM_METADATA), &metadata_binary).map_err(|error| failure(format!("{error:?}")))?;
    let catalog = compiled(organization)?;

    for (interface_name, implementation_name) in DOCUMENTS {
        let bytes = |name: &str| {
            let interface =
                catalog.interfaces().find(|document| document.id.name == name).map(|document| document.bytes.clone());
            let implementation = catalog
                .implementations()
                .find(|document| document.id.name == name)
                .map(|document| document.bytes.clone());

            interface.or(implementation).ok_or_else(|| failure(format!("{name} did not compile")))
        };
        let interface = bytes(interface_name)?;
        let implementation = bytes(implementation_name)?;
        let interface = Named { name: interface_name, document: &interface };
        let implementation = Named { name: implementation_name, document: &implementation };
        organization.publish_approved(svm, &interface, &implementation)?;
    }

    Ok(())
}

/// A program whose upgrade authority is `authority`, a buffer of a new executable, the authority's
/// verify record, and the program's canonical IDL with a buffer of a new IDL. `authority` holds both
/// buffers.
pub(crate) struct Release {
    pub(crate) program: Address,
    pub(crate) program_data: Address,
    pub(crate) buffer: Address,
    pub(crate) metadata: Address,
    pub(crate) idl_buffer: Address,
}

impl Release {
    pub(crate) fn place(svm: &mut LiteSVM, authority: &Address) -> Result<Self, Failure> {
        let set = |svm: &mut LiteSVM, address: Address, account: solana_account::Account| {
            svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))
        };
        let program = Address::new_unique();
        svm.add_program(program, OLD_EXECUTABLE).map_err(|error| failure(format!("{error:?}")))?;
        let (program_data, _) = Address::find_program_address(&[program.as_ref()], &address(LOADER));
        let mut data_account = svm.get_account(&program_data).ok_or_else(|| failure("no program data".into()))?;
        let Some([tag, key @ ..]) = data_account.data.get_mut(12..45) else {
            return Err(failure("the program data is too short".into()));
        };
        *tag = 1;
        key.copy_from_slice(authority.as_ref());
        set(svm, program_data, data_account)?;

        let buffer = Address::new_unique();
        let buffer_data = [&1u32.to_le_bytes()[..], &[1], authority.as_ref(), NEW_EXECUTABLE].concat();
        set(svm, buffer, account(svm, LOADER, buffer_data))?;

        let (record, _) = Address::find_program_address(
            &[b"otter_verify", authority.as_ref(), program.as_ref()],
            &address(VERIFY_PROGRAM),
        );
        let text =
            |value: &str| [&u32::try_from(value.len()).unwrap_or(0).to_le_bytes()[..], value.as_bytes()].concat();
        let record_data = [
            &BUILD_PARAMS_DISCRIMINATOR[..],
            program.as_ref(),
            authority.as_ref(),
            &text("0.4.1"),
            &text(REPOSITORY),
            &text(COMMIT),
            &0u32.to_le_bytes(),
            &0u64.to_le_bytes(),
            &[255],
        ]
        .concat();
        set(svm, record, account(svm, VERIFY_PROGRAM, record_data))?;

        let (metadata, _) = Address::find_program_address(&[program.as_ref(), &IDL_SEED], &address(PROGRAM_METADATA));
        let mut metadata_account =
            account(svm, PROGRAM_METADATA, metadata_data(2, &program, &Address::default(), OLD_IDL));
        metadata_account.lamports = SOL;
        set(svm, metadata, metadata_account)?;
        let idl_buffer = Address::new_unique();
        set(svm, idl_buffer, account(svm, PROGRAM_METADATA, metadata_data(1, &program, authority, NEW_IDL)))?;

        Ok(Self { program, program_data, buffer, metadata, idl_buffer })
    }

    /// Writes `idl` to the IDL buffer, and leaves the metadata account with only the rent of its IDL.
    pub(crate) fn write_idl(&self, svm: &mut LiteSVM, authority: &Address, idl: &[u8]) -> Result<(), Failure> {
        let buffer = account(svm, PROGRAM_METADATA, metadata_data(1, &self.program, authority, idl));
        svm.set_account(self.idl_buffer, buffer).map_err(|error| failure(format!("{error:?}")))?;
        let mut metadata = svm.get_account(&self.metadata).ok_or_else(|| failure("no metadata account".into()))?;
        metadata.lamports = svm.minimum_balance_for_rent_exemption(metadata.data.len());

        svm.set_account(self.metadata, metadata).map_err(|error| failure(format!("{error:?}")))
    }

    /// The program runs the new executable, and its IDL is the new IDL.
    pub(crate) fn landed(&self, svm: &LiteSVM) -> bool {
        let executable = svm.get_account(&self.program_data).map(|account| account.data).unwrap_or_default();
        let idl = svm.get_account(&self.metadata).map(|account| account.data).unwrap_or_default();

        executable.get(PROGRAM_DATA_HEADER..).is_some_and(|installed| installed.starts_with(NEW_EXECUTABLE))
            && idl.get(METADATA_HEADER..) == Some(NEW_IDL)
    }

    /// The messages that name the new executable's hash and the new IDL's hash. The IDL's names its
    /// authority as `authority`.
    pub(crate) fn upgrade_text(&self) -> String {
        format!(
            "upgrade program {} to executable with SHA-256 {} from buffer {}; its upgrade authority's verify record \
             names \"{REPOSITORY}\" at commit {COMMIT}",
            self.program,
            hex_hash(trimmed_executable()),
            self.buffer
        )
    }

    pub(crate) fn idl_text(&self, authority: &str) -> String {
        format!(
            "set IDL of program {} to json/utf8/uncompressed bytes with SHA-256 {} from buffer {} as {authority}{}",
            self.program,
            hex_hash(NEW_IDL),
            self.idl_buffer,
            rent_text(authority)
        )
    }

    /// The message of `bpf.program.release`, which names both hashes.
    pub(crate) fn release_text(&self, authority: &Address) -> String {
        format!(
            "{}; set its IDL to json/utf8/uncompressed bytes with SHA-256 {} from buffer {}{}",
            self.upgrade_text(),
            hex_hash(NEW_IDL),
            self.idl_buffer,
            rent_text(&authority.to_string())
        )
    }

    /// The inputs of `program.release`.
    pub(crate) fn release_inputs(&self, authority: &Address) -> String {
        format!(
            r#"{{ "authority": "{authority}", "program": "{}", "buffer": "{}", "idlBuffer": "{}" }}"#,
            self.program, self.buffer, self.idl_buffer
        )
    }
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let organization = Organization::create(&mut svm, "solana.org")?;
    publish_program_documents(&mut svm, &organization)?;
    let authority = funded(&mut svm, 10 * SOL)?;
    let release = Release::place(&mut svm, &authority.pubkey())?;
    svm.warp_to_slot(100);

    Ok(Setup { svm, organization, authority, release })
}

/// A metadata account of the program, or a buffer, holding `data` as JSON in UTF-8.
fn metadata_data(discriminator: u8, program: &Address, authority: &Address, data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).unwrap_or(0).to_le_bytes();

    [
        &[discriminator][..],
        program.as_ref(),
        authority.as_ref(),
        &[1, 1],
        &IDL_SEED,
        &[1, 0, 1, 0],
        &length,
        &[0; 5],
        data,
    ]
    .concat()
}

fn intent_documents(setup: &Setup, interface: &str, implementation: &str, inputs: &str) -> Result<Documents, Failure> {
    let catalog = compiled(&setup.organization)?;
    let compiled = catalog.compile_intent(&intent_text(interface, implementation, inputs)).map_err(report)?;

    Ok(Documents::from_compiled(compiled, &setup.authority.pubkey()))
}

fn upgrade_documents(setup: &Setup) -> Result<Documents, Failure> {
    let inputs = format!(
        r#"{{ "authority": "{0}", "program": "{1}", "buffer": "{2}" }}"#,
        setup.authority.pubkey(),
        setup.release.program,
        setup.release.buffer
    );

    intent_documents(setup, UPGRADE, UPGRADE_IMPLEMENTATION, &inputs)
}

/// The rent part of an IDL set's message, with the default rent cap.
fn rent_text(authority: &str) -> String {
    format!("; pay at most 0.1 SOL of rent; spare rent goes to {authority}")
}

/// The SHA-256 of `bytes` in hexadecimal, as a message names it.
fn hex_hash(bytes: &[u8]) -> String {
    solana_sha256_hasher::hashv(&[bytes]).to_bytes().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The new executable without the zeros that end it, which the builder hashes.
fn trimmed_executable() -> &'static [u8] {
    let end = NEW_EXECUTABLE.iter().rposition(|byte| *byte != 0).map_or(0, |last| last.saturating_add(1));

    NEW_EXECUTABLE.get(..end).unwrap_or_default()
}

fn idl_documents(setup: &Setup, buffer: &Address) -> Result<Documents, Failure> {
    let inputs = format!(
        r#"{{ "authority": "{}", "program": "{}", "buffer": "{buffer}" }}"#,
        setup.authority.pubkey(),
        setup.release.program
    );

    intent_documents(setup, "program.setIdl", "pmp.program.setIdl", &inputs)
}

#[test]
fn the_authority_sets_the_idl_that_the_message_names() {
    let mut setup = setup().unwrap();
    let plan = prepare(&setup.svm, &idl_documents(&setup, &setup.release.idl_buffer).unwrap()).unwrap();
    assert!(plan.message.contains(&setup.release.idl_text(&setup.authority.pubkey().to_string())), "{}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&setup.authority]).unwrap();
    let metadata = setup.svm.get_account(&setup.release.metadata).unwrap();
    assert_eq!(&metadata.data[METADATA_HEADER..], NEW_IDL);
    assert_eq!(metadata.lamports, setup.svm.minimum_balance_for_rent_exemption(metadata.data.len()));
}

/// The metadata account holds the rent of the old IDL, so the rent payer adds the rent of the
/// growth. The `Rent:` line states it, and the guards hold the authority to it.
#[test]
fn the_rent_payer_adds_the_rent_of_a_larger_idl() {
    let mut setup = setup().unwrap();
    let idl = [NEW_IDL, &[b' '; 1_000]].concat();
    setup.release.write_idl(&mut setup.svm, &setup.authority.pubkey(), &idl).unwrap();
    let metadata_before = setup.svm.get_account(&setup.release.metadata).unwrap();
    let growth_rent =
        setup.svm.minimum_balance_for_rent_exemption(METADATA_HEADER + idl.len()) - metadata_before.lamports;
    let authority_before = setup.svm.get_account(&setup.authority.pubkey()).unwrap().lamports;

    let plan = prepare(&setup.svm, &idl_documents(&setup, &setup.release.idl_buffer).unwrap()).unwrap();
    let sent = send_plan(&mut setup.svm, &plan, &[&setup.authority]).unwrap();

    let rent_sol = format!("0.{growth_rent:09}");
    let rent_line = format!("\nRent: up to {} SOL\n", rent_sol.trim_end_matches('0'));
    assert!(plan.message.contains(&rent_line), "{}", plan.message);
    let metadata = setup.svm.get_account(&setup.release.metadata).unwrap();
    assert_eq!(&metadata.data[METADATA_HEADER..], idl);
    assert_eq!(metadata.lamports, metadata_before.lamports + growth_rent);
    let authority_after = setup.svm.get_account(&setup.authority.pubkey()).unwrap().lamports;
    assert_eq!(authority_before - authority_after, sent.fee + growth_rent);
}

/// The runtime lets the calls under one `execute` grow an account by at most 10,240 bytes.
#[test]
fn the_builder_refuses_a_growth_that_one_execute_cannot_make() {
    let mut setup = setup().unwrap();
    let idl = [NEW_IDL, &[b' '; 10_241]].concat();
    setup.release.write_idl(&mut setup.svm, &setup.authority.pubkey(), &idl).unwrap();

    let refused = prepare(&setup.svm, &idl_documents(&setup, &setup.release.idl_buffer).unwrap()).unwrap_err();

    assert!(refused.to_string().contains("idlGrowsTooMuch"), "{refused}");
}

/// Another key could rewrite the buffer after the plan, so the bytes that land would not be the
/// bytes whose hash the message names.
#[test]
fn the_builder_refuses_an_idl_buffer_that_another_key_controls() {
    let mut setup = setup().unwrap();
    let foreign = metadata_data(1, &setup.release.program, &Address::new_unique(), NEW_IDL);
    let foreign = account(&setup.svm, PROGRAM_METADATA, foreign);
    setup.svm.set_account(setup.release.idl_buffer, foreign).unwrap();
    let refused = prepare(&setup.svm, &idl_documents(&setup, &setup.release.idl_buffer).unwrap()).unwrap_err();

    assert!(refused.to_string().contains("bufferAuthority"), "{refused}");
}

#[test]
fn the_authority_upgrades_a_program_to_the_executable_that_the_message_names() {
    let mut setup = setup().unwrap();
    let plan = prepare(&setup.svm, &upgrade_documents(&setup).unwrap()).unwrap();
    assert!(plan.message.contains(&setup.release.upgrade_text()), "{}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&setup.authority]).unwrap();

    let data = setup.svm.get_account(&setup.release.program_data).unwrap().data;
    assert_eq!(&data[PROGRAM_DATA_HEADER..PROGRAM_DATA_HEADER + NEW_EXECUTABLE.len()], NEW_EXECUTABLE);
}

/// One builder emits the upgrade and the IDL set, so one `execute` covers both, and the
/// message names both hashes.
#[test]
fn one_intent_upgrades_a_program_and_sets_its_idl() {
    let mut setup = setup().unwrap();
    let inputs = setup.release.release_inputs(&setup.authority.pubkey());
    let release = intent_documents(&setup, RELEASE, RELEASE_IMPLEMENTATION, &inputs).unwrap();

    let plan = prepare(&setup.svm, &release).unwrap();
    assert!(plan.message.contains(&setup.release.release_text(&setup.authority.pubkey())), "{}", plan.message);
    assert_eq!(plan.intents.iter().filter(|intent| intent.verify.is_some()).count(), 1);

    send_plan(&mut setup.svm, &plan, &[&setup.authority]).unwrap();
    assert!(setup.release.landed(&setup.svm));
}
