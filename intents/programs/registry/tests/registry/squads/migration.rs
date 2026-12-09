//! A bunker that devnet held as a `BunkerV2`, after `migrate_bunker`: its vault, the vault's `my
//! vault` label and its Squads membership are the same, and its owner's next text runs. The vault's
//! seeds name only the owner, so the migration moves none of them.

use anchor_lang::solana_program::instruction::{AccountMeta as SolanaMeta, Instruction as SolanaInstruction};
use anchor_lang::{Id, InstructionData};
use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_check_call::bunker::{BunkerAccount, MessageAge};
use sdp_intents_squads::EXECUTE;

use super::*;

/// The first 8 bytes of the SHA-256 of `account:BunkerV2`, and where the two layouts differ: the
/// end of the fields that they share, the start of the count in a `BunkerV1`, and the version.
const BUNKER_V2_DISCRIMINATOR: [u8; 8] = [197, 31, 66, 241, 185, 128, 178, 110];
const SHARED_FIELDS_END: usize = 8 + 325;
const V1_COUNT: usize = 8 + 400;
const V2_VERSION: usize = 8 + 32;
const LOOKUP_AGE: core::ops::Range<usize> = 42..46;

/// The account at `address`, or a failure when the chain holds none.
fn data(setup: &Setup, address: &Address) -> Result<Vec<u8>, Failure> {
    setup.svm.get_account(address).map(|account| account.data).ok_or_else(|| failure(format!("no {address}")))
}

fn place(setup: &mut Setup, address: Address, data: Vec<u8>) -> Result<(), Failure> {
    let account = solana_account::Account {
        lamports: setup.svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: bunker::ID,
        executable: false,
        rent_epoch: 0,
    };

    setup.svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))
}

/// Rewrites the owner's open bunker in the `BunkerV2` layout, and gives its lookup `age`, as devnet
/// held them before the migration.
fn as_devnet_held(setup: &mut Setup, owner: &Address, age: u32) -> Result<(), Failure> {
    let addresses = bunker_call::addresses(&spec_address(owner)).map_err(failure)?;
    let current = data(setup, &solana(&addresses.bunker))?;
    let shared = current.get(8..SHARED_FIELDS_END).ok_or_else(|| failure("no header".to_owned()))?;
    let scope = current.get(V1_COUNT..).ok_or_else(|| failure("no scope".to_owned()))?;
    let mut held = [&BUNKER_V2_DISCRIMINATOR[..], shared, &[0; 3], scope].concat();
    *held.get_mut(V2_VERSION).ok_or_else(|| failure("no version".to_owned()))? = 2;
    place(setup, solana(&addresses.bunker), held)?;

    let lookup = solana(&bunker_call::wallet_lookup_address(&addresses.vault).map_err(failure)?);
    let mut held = data(setup, &lookup)?;
    held.get_mut(LOOKUP_AGE).ok_or_else(|| failure("no age".to_owned()))?.copy_from_slice(&age.to_le_bytes());

    place(setup, lookup, held)
}

fn migrate(setup: &mut Setup, relayer: &Keypair, owner: &Address) -> Result<(), Failure> {
    let addresses = bunker_call::addresses(&spec_address(owner)).map_err(failure)?;
    let lookup = bunker_call::wallet_lookup_address(&addresses.vault).map_err(failure)?;
    let instruction = SolanaInstruction {
        program_id: bunker::ID,
        accounts: vec![
            SolanaMeta::new(relayer.pubkey(), true),
            SolanaMeta::new(solana(&addresses.bunker), false),
            SolanaMeta::new_readonly(solana(&addresses.vault), false),
            SolanaMeta::new(solana(&lookup), false),
            SolanaMeta::new_readonly(anchor_lang::programs::System::id(), false),
        ],
        data: bunker::instruction::MigrateBunker { owner: *owner }.data(),
    };
    let blockhash = setup.svm.latest_blockhash();
    let message = anchor_v2_testing::Message::new_with_blockhash(&[instruction], Some(&relayer.pubkey()), &blockhash);
    let transaction = anchor_v2_testing::VersionedTransaction::try_new(
        anchor_v2_testing::VersionedMessage::Legacy(message),
        &[relayer],
    )
    .map_err(|error| failure(error.to_string()))?;
    let sent = setup.svm.send_transaction(transaction);
    setup.svm.expire_blockhash();

    sent.map(drop).map_err(|failed| failure(format!("{:?}", failed.err)))
}

/// The owner's execute of the stored transfer, which the bunker's vault runs as a member.
fn execute_transfer(setup: &mut Setup, relayer: &Keypair, owner: &Keypair) -> Result<(), Failure> {
    approve_as_proposer(setup)?;
    let plan = vote_plan(setup, Vote::Execute, TRANSACTION_INDEX, &relayer.pubkey())?;
    let call = bunker_call(setup, &plan, owner)?;

    send_signed(setup, owner, relayer, &call, &call.text.clone())
}

#[test]
fn a_migrated_bunker_keeps_its_vault_label_and_membership_and_executes() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, EXECUTE).unwrap();
    let addresses = bunker_call::addresses(&spec_address(&owner.pubkey())).unwrap();
    let book = solana(&sdp_intents_registry_client::labels_address(&addresses.vault, "").unwrap());
    let (book_before, multisig_before) = (data(&setup, &book).unwrap(), data(&setup, &setup.multisig).unwrap());
    as_devnet_held(&mut setup, &owner.pubkey(), 86_400).unwrap();
    assert!(bunker_call::nonces(&data(&setup, &solana(&addresses.bunker)).unwrap()).is_none());

    migrate(&mut setup, &relayer, &owner.pubkey()).unwrap();

    let migrated = data(&setup, &solana(&addresses.bunker)).unwrap();
    let account = BunkerAccount::parse(&migrated).unwrap();
    assert_eq!(account.maximum(), MessageAge::try_from(86_400).unwrap());
    assert_eq!(solana(&addresses.vault), setup.voter);
    assert_eq!(data(&setup, &book).unwrap(), book_before);
    assert_eq!(data(&setup, &setup.multisig).unwrap(), multisig_before);

    execute_transfer(&mut setup, &relayer, &owner).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}
