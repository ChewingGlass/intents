//! A wallet that delegates to a mainnet vote account through the mainnet Stake program in LiteSVM,
//! with another wallet as the fee payer and the rent payer.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use solana_address::Address;

use intents_program_testing::{fixture_program, load_fixture_accounts, prepare, read, send, Documents};
use stake_builder::{seed, stake_account_at};

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../../target/deploy/stake_builder.so");
const FIXTURE_ACCOUNTS: &str = include_str!("../../fixtures/accounts.json");
pub const INTERFACE: &str =
    include_str!("../../../../../definitions/solana.org/compiled/interfaces/stake/delegate.json");
pub const IMPLEMENTATION: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/stakeProgram/delegate.json");
const LIST_INTERFACE: &str = include_str!("../../../../../definitions/solana.org/compiled/interfaces/stake/list.json");
const LIST_IMPLEMENTATION: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/stakeProgram/list.json");

const STAKE: Address = Address::from_str_const("Stake11111111111111111111111111111111111111");
pub const VOTE: Address = Address::from_str_const("CertusDeBmqN8ZawdkxK5kFGMwBXdudvWHYwtNgNhvLu");
pub const SOL: u64 = 1_000_000_000;
pub const AMOUNT: u64 = 2 * SOL;

pub struct Setup {
    pub svm: LiteSVM,
    pub fee_payer: Keypair,
    pub owner: Keypair,
}

pub fn setup() -> Result<Setup, String> {
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(stake_builder::id(), BUILDER_PROGRAM).map_err(debug)?;
    svm.add_program(STAKE, &fixture_program(env!("CARGO_MANIFEST_DIR"), "stake.so")?).map_err(debug)?;
    load_fixture_accounts(&mut svm, FIXTURE_ACCOUNTS)?;

    let (fee_payer, owner) = (Keypair::new(), Keypair::new());

    for wallet in [&fee_payer, &owner] {
        svm.airdrop(&wallet.pubkey(), 5 * SOL).map_err(|failed| format!("{:?}", failed.err))?;
    }

    Ok(Setup { svm, fee_payer, owner })
}

pub fn documents(setup: &Setup, amount: u64) -> Result<Documents, String> {
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/stake.delegate@^2",
  "implementation": "solana.org/stakeProgram.delegate@^2",
  "inputs": {{ "owner": "{}", "validator": "{VOTE}", "amount": "{amount}" }}
}}"#,
        setup.owner.pubkey(),
    );

    Documents::compile(&[INTERFACE], &[IMPLEMENTATION], &intent, &setup.fee_payer.pubkey()).map(Documents::built_only)
}

pub fn stake_address(owner: &Address, index: u8) -> Option<Address> {
    let seed = seed(index);
    let at = stake_account_at(owner, &seed).address().ok()?;

    Some(Address::new_from_array(at.to_bytes()))
}

pub fn delegate(setup: &mut Setup, amount: u64) -> Result<(), String> {
    let plan = prepare(&setup.svm, &documents(setup, amount)?).map_err(debug)?;
    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug)?;
    setup.svm.expire_blockhash();

    Ok(())
}

/// The outputs of `stakeProgram.list` for the owner.
pub fn list(setup: &Setup) -> Result<Vec<u8>, String> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/stake.list@^1",
  "implementation": "solana.org/stakeProgram.list@^1", "inputs": {{ "owner": "{}" }} }}"#,
        setup.owner.pubkey(),
    );
    let documents = Documents::compile(&[LIST_INTERFACE], &[LIST_IMPLEMENTATION], &intent, &setup.fee_payer.pubkey())?;

    Ok(read(&setup.svm, &documents)?.result.outputs)
}

pub fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}
