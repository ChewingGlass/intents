//! The program upgrade authority appoints the pause authority.
//! The pause authority can renew a pause or end it.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id, InstructionData};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use bunker::{ExecuteArgs, OwnerSignatureArgs, OwnerSignatureSource, OWNER_ED25519};

mod support;

const SOL: u64 = 1_000_000_000;
const PAUSED: u32 = 6022;
const NOT_PAUSE_AUTHORITY: u32 = 6023;
const NOT_UPGRADE_AUTHORITY: u32 = 6024;
/// `BPFLoaderUpgradeab1e11111111111111111111111`.
const LOADER: Address = Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

type Tested<T = ()> = Result<T, String>;

fn send(svm: &mut LiteSVM, instruction: Instruction, signers: &[&Keypair]) -> Tested {
    let payer = signers.first().ok_or("no payer")?;
    let message = Message::new_with_blockhash(&[instruction], Some(&payer.pubkey()), &svm.latest_blockhash());
    let transaction = VersionedTransaction::try_new(VersionedMessage::Legacy(message), signers).map_err(debug)?;
    let sent = svm.send_transaction(transaction);
    svm.expire_blockhash();

    sent.map(drop).map_err(|failed| format!("{:?}", failed.err))
}

fn refused_with(refused: Tested, code: u32) -> bool {
    refused.is_err_and(|error| error.contains(&format!("Custom({code})")))
}

fn change(data: Vec<u8>, signer: &Address) -> Instruction {
    let accounts = vec![
        AccountMeta::new(support::pause_address(), false),
        AccountMeta::new(*signer, true),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
    ];

    Instruction { program_id: bunker::ID, accounts, data }
}

fn rotate(authority: &Address, program_data: Address, next: Address) -> Instruction {
    let mut instruction = change(bunker::instruction::SetPauseAuthority { pause_authority: next }.data(), authority);
    instruction.accounts.insert(2, AccountMeta::new_readonly(program_data, false));

    instruction
}

fn set_upgrade_authority(svm: &mut LiteSVM, authority: &Keypair) -> Tested<Address> {
    let program_data = Address::find_program_address(&[bunker::ID.as_ref()], &LOADER).0;
    let mut account = svm.get_account(&program_data).ok_or("no program data")?;
    let [tag, key @ ..] = account.data.get_mut(12..45).ok_or("short program data")? else {
        return Err("short program data".to_owned());
    };

    *tag = 1;
    key.copy_from_slice(authority.pubkey().as_ref());
    svm.set_account(program_data, account).map_err(debug)?;

    Ok(program_data)
}

fn set_time(svm: &mut LiteSVM, unix_timestamp: i64) {
    let mut clock: solana_clock::Clock = svm.get_sysvar();
    clock.unix_timestamp = unix_timestamp;
    svm.set_sysvar(&clock);
}

/// An execute of the first bunker of `owner`, whose account checks run before its arguments do.
fn execute(owner: &Address) -> Instruction {
    let bunker = support::bunker_of(owner);
    let args = ExecuteArgs {
        vault_index: 0,
        relay_fee: None,
        invocation: &[],
        issued_at: 0,
        lane: 0,
        nonce: [0; 32],
        envelope: &[],
        signature: OwnerSignatureSource::Args(OwnerSignatureArgs { kind: OWNER_ED25519, bytes: &[0; 64] }),
    };
    let accounts = vec![
        AccountMeta::new(bunker, false),
        AccountMeta::new(support::vault_at(&bunker, 0), false),
        AccountMeta::new_readonly(support::REGISTRY, false),
        support::no_owner_key(),
        AccountMeta::new(bunker::ID, false),
        AccountMeta::new_readonly(support::pause_address(), false),
    ];

    Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::Execute { args }.data() }
}

#[test]
fn the_pause_address_is_the_pda_of_its_seed() {
    let derived = Address::find_program_address(&[bunker::PAUSE_SEED], &bunker::ID).0;

    assert_eq!(derived, support::pause_address());
}

/// Only the upgrade authority in the program data creates the pause, and only once.
#[test]
fn only_the_upgrade_authority_creates_the_pause_once() -> Tested {
    let mut svm = LiteSVM::new();
    svm.add_program(bunker::ID, include_bytes!("../../target/deploy/bunker.so")).map_err(debug)?;
    let upgrade_authority = Keypair::new();
    let impostor = Keypair::new();
    for key in [&upgrade_authority, &impostor] {
        svm.airdrop(&key.pubkey(), SOL).map_err(debug)?;
    }

    let program_data = set_upgrade_authority(&mut svm, &upgrade_authority)?;

    let initialize = |signer: &Keypair| Instruction {
        program_id: bunker::ID,
        accounts: vec![
            AccountMeta::new(signer.pubkey(), true),
            AccountMeta::new_readonly(signer.pubkey(), true),
            AccountMeta::new_readonly(program_data, false),
            AccountMeta::new(support::pause_address(), false),
            AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
        ],
        data: bunker::instruction::InitializePause { pause_authority: Keypair::new().pubkey() }.data(),
    };

    assert!(refused_with(send(&mut svm, initialize(&impostor), &[&impostor]), NOT_UPGRADE_AUTHORITY));
    send(&mut svm, initialize(&upgrade_authority), &[&upgrade_authority])?;
    assert!(send(&mut svm, initialize(&upgrade_authority), &[&upgrade_authority]).is_err());

    Ok(())
}

#[test]
fn a_pause_expires_one_day_after_its_latest_renewal() -> Tested {
    let mut svm = support::svm()?;
    let relayer = Keypair::new();
    let authority = support::pause_authority();
    for key in [&relayer, &authority] {
        svm.airdrop(&key.pubkey(), SOL).map_err(debug)?;
    }

    let owner = Keypair::new();
    let create_key = support::create_key(&owner.pubkey());
    send(&mut svm, support::open(&relayer.pubkey(), &owner), &[&relayer, &create_key])?;
    support::set_pause(&mut svm, &authority.pubkey(), true)?;
    assert!(!refused_with(send(&mut svm, execute(&owner.pubkey()), &[&relayer]), PAUSED));

    let pause = bunker::instruction::SetPaused { paused: true }.data();
    assert!(refused_with(send(&mut svm, change(pause.clone(), &relayer.pubkey()), &[&relayer]), NOT_PAUSE_AUTHORITY));
    set_time(&mut svm, 10);
    send(&mut svm, change(pause.clone(), &authority.pubkey()), &[&authority])?;
    set_time(&mut svm, 20);
    send(&mut svm, change(pause, &authority.pubkey()), &[&authority])?;
    set_time(&mut svm, 19 + bunker::MAX_PAUSE_SECONDS);
    assert!(refused_with(send(&mut svm, execute(&owner.pubkey()), &[&relayer]), PAUSED));
    set_time(&mut svm, 20 + bunker::MAX_PAUSE_SECONDS);
    assert!(!refused_with(send(&mut svm, execute(&owner.pubkey()), &[&relayer]), PAUSED));

    Ok(())
}

#[test]
fn only_the_upgrade_authority_replaces_the_pause_authority() -> Tested {
    let mut svm = support::svm()?;
    let authority = support::pause_authority();
    let upgrade = Keypair::new();
    let next = Keypair::new();
    for key in [&authority, &upgrade, &next] {
        svm.airdrop(&key.pubkey(), SOL).map_err(debug)?;
    }

    let owner = Keypair::new();
    let create_key = support::create_key(&owner.pubkey());
    send(&mut svm, support::open(&upgrade.pubkey(), &owner), &[&upgrade, &create_key])?;

    let program_data = set_upgrade_authority(&mut svm, &upgrade)?;
    let pause = bunker::instruction::SetPaused { paused: true }.data();
    send(&mut svm, change(pause.clone(), &authority.pubkey()), &[&authority])?;
    assert!(refused_with(
        send(&mut svm, rotate(&authority.pubkey(), program_data, next.pubkey()), &[&authority]),
        NOT_UPGRADE_AUTHORITY
    ));

    send(&mut svm, rotate(&upgrade.pubkey(), program_data, next.pubkey()), &[&upgrade])?;
    assert!(!refused_with(send(&mut svm, execute(&owner.pubkey()), &[&upgrade]), PAUSED));
    assert!(refused_with(
        send(&mut svm, change(pause.clone(), &authority.pubkey()), &[&authority]),
        NOT_PAUSE_AUTHORITY
    ));
    send(&mut svm, change(pause, &next.pubkey()), &[&next])?;
    assert!(refused_with(send(&mut svm, execute(&owner.pubkey()), &[&upgrade]), PAUSED));

    Ok(())
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
