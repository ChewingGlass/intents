//! `build_propose_v1` reads the stated intent's documents only from the registry's version accounts.

mod common;

use anchor_v2_testing::{Keypair, Signer};
use intents_spec::REGISTRY_PROGRAM;
use intents_squads as squads;

use common::{set_account, solana, spec, squad, staged_build};

/// `build_propose_v1` of the squads builder.
const BUILD_PROPOSE: [u8; 8] = [0x42, 0xaa, 0x06, 0xaf, 0xee, 0x3e, 0x1b, 0xed];
const TRANSACTION_INDEX: u64 = 1;
/// The version and the publish slot of a version account, after its discriminator.
const VERSION_FIXED: [u8; 14] = [0; 14];
const DOCUMENT: [u8; 64] = [1; 64];
const SYSTEM_PROGRAM: intents_spec::Address = intents_spec::Address([0; 32]);

fn anchor_account(name: &str) -> [u8; 8] {
    let digest = solana_sha256_hasher::hash(format!("account:{name}").as_bytes()).to_bytes();

    digest.first_chunk::<8>().copied().unwrap_or_default()
}

/// The refusal of a proposal whose interface and implementation accounts the registry owns with
/// these discriminators, over a document that does not parse.
fn refusal_with(discriminators: [[u8; 8]; 2]) -> Result<String, String> {
    let mut squad = squad(1)?;
    let member = spec(&squad.members.remove(0).pubkey());
    let [interface, implementation] = [(); 2].map(|()| spec(&Keypair::new().pubkey()));

    for (address, discriminator) in [interface, implementation].iter().zip(discriminators) {
        let document_len = u32::try_from(DOCUMENT.len()).map_err(|error| error.to_string())?.to_le_bytes();
        let data = [&discriminator[..], &VERSION_FIXED, &document_len, &DOCUMENT].concat();
        set_account(&mut squad.svm, &solana(address), &REGISTRY_PROGRAM, data)?;
    }

    // `{builder.bumps}` holds only the signing count, and the call passes no signing account.
    let bumps = [1, 0, 0, 0, 0];
    let intent = [&4u32.to_le_bytes()[..], &[1; 4]].concat();
    let none = [0u8];
    // A build of four empty lists, so the builder reaches the documents.
    let stated_build = [&16u32.to_le_bytes()[..], &[0; 16]].concat();
    let args = [&TRANSACTION_INDEX.to_le_bytes()[..], &intent, &none, &none, &none, &stated_build, &bumps].concat();
    let accounts = [
        squad.multisig,
        member,
        squads::transaction_address(&squad.multisig, TRANSACTION_INDEX)?,
        squads::proposal_address(&squad.multisig, TRANSACTION_INDEX)?,
        interface,
        implementation,
        squad.vault,
        SYSTEM_PROGRAM,
        spec(&Keypair::new().pubkey()),
    ];

    match staged_build(&mut squad.svm, &[&BUILD_PROPOSE[..], &args].concat(), &accounts, &member) {
        Ok(_) => Err("the builder built the proposal".into()),
        Err(refusal) => Ok(refusal),
    }
}

fn is_wrong_account(refusal: Result<String, String>) -> bool {
    refusal.is_ok_and(|refusal| refusal.starts_with("InstructionError(3, InvalidAccountData)"))
}

/// A registry buffer holds bytes that its writer chose, so a document there is not a published one.
#[test]
fn a_registry_buffer_is_not_a_version_of_the_stated_intent() {
    let buffer = anchor_account("BufferV1");

    assert!(is_wrong_account(refusal_with([buffer, anchor_account("ImplementationV1")])));
    assert!(is_wrong_account(refusal_with([anchor_account("InterfaceV1"), buffer])));
}

#[test]
fn an_interface_version_is_not_the_stated_intents_implementation() {
    let interface = anchor_account("InterfaceV1");

    assert!(is_wrong_account(refusal_with([interface, interface])));
}

/// The version accounts pass, so the builder reads their documents, which do not parse.
#[test]
fn the_builder_reads_the_documents_of_version_accounts() {
    let versions = [anchor_account("InterfaceV1"), anchor_account("ImplementationV1")];

    assert_eq!(refusal_with(versions), Ok("badIntent".into()));
}
