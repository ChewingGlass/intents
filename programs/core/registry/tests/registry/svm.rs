//! LiteSVM with the registry and the test builder, and a transaction sender whose failure names
//! the custom error code.

use anchor_lang::solana_program::instruction::Instruction;
use anchor_lang::Address;
use anchor_v2_testing::litesvm::types::TransactionMetadata;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use intents_planner::Plan;
use intents_program_testing::SendError;

use crate::client;

const REGISTRY: &[u8] = include_bytes!("../../../../target/deploy/registry.so");
const TEST_BUILDER: &[u8] = include_bytes!("../../../../target/deploy/test_builder.so");
pub const SOL: u64 = 1_000_000_000;

#[derive(Debug)]
pub struct Failure {
    pub error: String,
    pub logs: Vec<String>,
}

/// The error, then the program logs, one line each.
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "{}", self.error)?;

        self.logs.iter().try_for_each(|line| writeln!(f, "  {line}"))
    }
}

impl From<anchor_lang::prelude::ProgramError> for Failure {
    fn from(error: anchor_lang::prelude::ProgramError) -> Self {
        Self { error: error.to_string(), logs: Vec::new() }
    }
}

impl Failure {
    pub fn custom_code(&self) -> Option<u32> {
        let (_, rest) = self.error.split_once("Custom(")?;
        let (code, _) = rest.split_once(')')?;

        code.parse().ok()
    }

    pub fn is(&self, error: impl Into<anchor_lang::Error>) -> bool {
        self.error.contains(&format!(", {:?})", error.into()))
    }
}

/// The registry's upgrade authority in every test, and the admin of its config.
pub fn registry_admin() -> Keypair {
    Keypair::new_from_array([7; 32])
}

/// The definition pause authority that the config of every test names. It is not the admin.
pub fn pause_authority() -> Keypair {
    Keypair::new_from_array([8; 32])
}

pub fn pause_admin() -> Keypair {
    Keypair::new_from_array([9; 32])
}

/// The registry with its config, which gates organizations to [`registry_admin`].
pub fn svm() -> Result<LiteSVM, Failure> {
    let mut svm = unconfigured_svm()?;
    let admin = registry_admin();
    let pauser = pause_authority();
    let pause_admin = pause_admin();
    for key in [&admin, &pauser, &pause_admin] {
        svm.airdrop(&key.pubkey(), 10 * SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;
    }

    let initialize = client::initialize_config(
        &admin.pubkey(),
        &admin.pubkey(),
        &admin.pubkey(),
        &pauser.pubkey(),
        &pause_admin.pubkey(),
    );
    send(&mut svm, &[initialize], &[&admin])?;

    Ok(svm)
}

/// The registry with [`registry_admin`] as its upgrade authority, and no config.
pub fn unconfigured_svm() -> Result<LiteSVM, Failure> {
    let mut svm = intents_program_testing::svm().map_err(failure)?;
    svm.add_program(registry::ID, REGISTRY).map_err(|error| failure(format!("{error:?}")))?;
    svm.add_program(test_builder::ID, TEST_BUILDER).map_err(|error| failure(format!("{error:?}")))?;
    set_upgrade_authority(&mut svm, &registry_admin().pubkey())?;

    Ok(svm)
}

/// LiteSVM deploys a program with no upgrade authority. The loader's program data keeps the
/// authority at bytes 12 to 45: a tag byte of 1, then the key.
fn set_upgrade_authority(svm: &mut LiteSVM, authority: &Address) -> Result<(), Failure> {
    let address = client::program_data_address();
    let mut account = svm.get_account(&address).ok_or_else(|| failure("the registry has no program data".into()))?;
    let Some([tag, key @ ..]) = account.data.get_mut(12..45) else {
        return Err(failure("the program data is too short".into()));
    };
    *tag = 1;
    key.copy_from_slice(authority.as_ref());

    svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))
}

/// The lamports of `address`, or zero when it holds no account.
pub fn lamports(svm: &LiteSVM, address: &Address) -> u64 {
    svm.get_account(address).map_or(0, |account| account.lamports)
}

thread_local! {
    static MADE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The next keypair of the running test. Each test runs on its own thread, so a test makes the same
/// keys on each run. A random key changes the compute units of each address that derives from it,
/// because the bump seed search takes a different number of tries.
pub fn keypair() -> Keypair {
    let at = MADE.with(|made| made.replace(made.get().saturating_add(1)));
    let mut seed = [0xA5; 32];
    seed.iter_mut().zip(at.to_le_bytes()).for_each(|(byte, count)| *byte = count);

    Keypair::new_from_array(seed)
}

/// A new keypair that holds `lamports`.
pub fn funded(svm: &mut LiteSVM, lamports: u64) -> Result<Keypair, Failure> {
    let keypair = keypair();
    svm.airdrop(&keypair.pubkey(), lamports).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    Ok(keypair)
}

/// Sends `instructions` in one transaction. The first signer pays the fee.
pub fn send(
    svm: &mut LiteSVM,
    instructions: &[Instruction],
    signers: &[&Keypair],
) -> Result<TransactionMetadata, Failure> {
    let fee_payer = signers.first().ok_or_else(|| failure("a transaction needs a fee payer".into()))?.pubkey();
    let message = Message::new_with_blockhash(instructions, Some(&fee_payer), &svm.latest_blockhash());
    let transaction = VersionedTransaction::try_new(VersionedMessage::Legacy(message), signers)
        .map_err(|error| failure(error.to_string()))?;
    let sent = svm.send_transaction(transaction);
    svm.expire_blockhash();

    sent.map_err(|failed| Failure { error: format!("{:?}", failed.err), logs: failed.meta.logs })
}

/// The program that last set return data in a simulation of `instructions`, and the data, also when
/// the transaction fails.
pub fn simulated_return_data(
    svm: &LiteSVM,
    instructions: &[Instruction],
    signers: &[&Keypair],
) -> Result<(Address, Vec<u8>), Failure> {
    let fee_payer = signers.first().ok_or_else(|| failure("a transaction needs a fee payer".into()))?.pubkey();
    let message = Message::new_with_blockhash(instructions, Some(&fee_payer), &svm.latest_blockhash());
    let transaction = VersionedTransaction::try_new(VersionedMessage::Legacy(message), signers)
        .map_err(|error| failure(error.to_string()))?;
    let returned = match svm.simulate_transaction(transaction) {
        Ok(simulated) => simulated.meta.return_data,
        Err(failed) => failed.meta.return_data,
    };

    Ok((returned.program_id, returned.data))
}

pub fn failure(error: String) -> Failure {
    Failure { error, logs: Vec::new() }
}

/// The compute units that the program at `program` used in a top-level instruction, from the log
/// line that the runtime writes when it returns.
pub fn units_consumed(logs: &[String], program: &anchor_lang::Address) -> Option<u64> {
    let prefix = format!("Program {program} consumed ");

    logs.iter().find_map(|line| line.strip_prefix(&prefix)?.split_once(' ')?.0.parse().ok())
}

/// Sends the plan's transaction with the harness, which puts the ComputeBudget instructions first.
pub fn send_plan(svm: &mut LiteSVM, plan: &Plan, signers: &[&Keypair]) -> Result<TransactionMetadata, Failure> {
    let sent = intents_program_testing::send(svm, plan, signers);
    svm.expire_blockhash();

    sent.map_err(send_failure)
}

pub fn send_failure(error: SendError) -> Failure {
    match error {
        SendError::Failed(failed) => Failure { error: format!("{:?}", failed.err), logs: failed.meta.logs },
        SendError::Sign(error) | SendError::TooLarge(error) => failure(error),
    }
}
