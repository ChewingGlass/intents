//! The bunker program's pause: only the upgrade authority creates it, only the pause authority
//! changes it, and every `execute` refuses while it holds. The registry's tests run a whole
//! execute, a cancel and a config authority's call against it (`squads/admin.rs`).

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
    let accounts = vec![AccountMeta::new(support::pause_address(), false), AccountMeta::new_readonly(*signer, true)];

    Instruction { program_id: bunker::ID, accounts, data }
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

    let program_data = Address::find_program_address(&[bunker::ID.as_ref()], &LOADER).0;
    let mut account = svm.get_account(&program_data).ok_or("no program data")?;
    let [tag, key @ ..] = account.data.get_mut(12..45).ok_or("short program data")? else {
        return Err("short program data".to_owned());
    };
    *tag = 1;
    key.copy_from_slice(upgrade_authority.pubkey().as_ref());
    svm.set_account(program_data, account).map_err(debug)?;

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

/// The pause authority pauses and moves itself. Another key is refused, and an execute refuses
/// while the pause holds.
#[test]
fn the_pause_authority_pauses_every_execute() -> Tested {
    let mut svm = support::svm()?;
    let relayer = Keypair::new();
    let authority = support::pause_authority();
    let next = Keypair::new();
    for key in [&relayer, &authority, &next] {
        svm.airdrop(&key.pubkey(), SOL).map_err(debug)?;
    }

    let owner = Keypair::new();
    let create_key = support::create_key(&owner.pubkey());
    send(&mut svm, support::open(&relayer.pubkey(), &owner), &[&relayer, &create_key])?;
    assert!(!refused_with(send(&mut svm, execute(&owner.pubkey()), &[&relayer]), PAUSED));

    let pause = bunker::instruction::SetPaused { paused: true }.data();
    assert!(refused_with(send(&mut svm, change(pause.clone(), &next.pubkey()), &[&next]), NOT_PAUSE_AUTHORITY));
    send(&mut svm, change(pause, &authority.pubkey()), &[&authority])?;
    assert!(refused_with(send(&mut svm, execute(&owner.pubkey()), &[&relayer]), PAUSED));

    let handover = bunker::instruction::SetPauseAuthority { pause_authority: next.pubkey() }.data();
    send(&mut svm, change(handover, &authority.pubkey()), &[&authority])?;
    let unpause = bunker::instruction::SetPaused { paused: false }.data();
    assert!(refused_with(
        send(&mut svm, change(unpause.clone(), &authority.pubkey()), &[&authority]),
        NOT_PAUSE_AUTHORITY
    ));
    send(&mut svm, change(unpause, &next.pubkey()), &[&next])?;
    assert!(!refused_with(send(&mut svm, execute(&owner.pubkey()), &[&relayer]), PAUSED));

    Ok(())
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
