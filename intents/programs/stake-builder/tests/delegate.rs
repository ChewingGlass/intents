//! The planner against stake-builder in LiteSVM, over the mainnet Stake program and a mainnet vote
//! account: a first delegation, a second one at the next seed, a refusal, and the list of the
//! delegations. Each plan is sent, signed by the owner, with another wallet as the fee payer and the
//! rent payer.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use solana_address::Address;

use sdp_intents_builder::refusal::Refusal as _;
use sdp_intents_planner::PlanError;
use sdp_intents_program_testing::{fixture_program, load_fixture_accounts, prepare, read, send, Documents};
use stake_builder::refusal::Refusal;
use stake_builder::{seed, stake_account_at};

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../target/deploy/stake_builder.so");
const FIXTURE_ACCOUNTS: &str = include_str!("../fixtures/accounts.json");
const INTERFACE: &str = include_str!("../../../definitions/chewing.glass/interfaces/stake/delegate.json");
const IMPLEMENTATION: &str =
    include_str!("../../../definitions/chewing.glass/implementations/stakeProgram/delegate.json");
const LIST_INTERFACE: &str = include_str!("../../../definitions/chewing.glass/interfaces/stake/list.json");
const LIST_IMPLEMENTATION: &str =
    include_str!("../../../definitions/chewing.glass/implementations/stakeProgram/list.json");

const STAKE: Address = Address::from_str_const("Stake11111111111111111111111111111111111111");
const VOTE: Address = Address::from_str_const("CertusDeBmqN8ZawdkxK5kFGMwBXdudvWHYwtNgNhvLu");
const SOL: u64 = 1_000_000_000;
const AMOUNT: u64 = 2 * SOL;

/// `StakeStateV2::Stake`, and the offsets of its fields.
const STAKE_STATE_STAKE: u32 = 2;
const STAKER: usize = 12;
const WITHDRAWER: usize = 44;
const VOTER: usize = 124;
const DELEGATED: usize = 156;

struct Setup {
    svm: LiteSVM,
    fee_payer: Keypair,
    owner: Keypair,
}

fn setup() -> Result<Setup, String> {
    let mut svm = sdp_intents_program_testing::svm()?;
    svm.add_program(stake_builder::id(), BUILDER_PROGRAM).map_err(debug)?;
    svm.add_program(STAKE, &fixture_program(env!("CARGO_MANIFEST_DIR"), "stake.so")?).map_err(debug)?;
    load_fixture_accounts(&mut svm, FIXTURE_ACCOUNTS)?;

    let (fee_payer, owner) = (Keypair::new(), Keypair::new());

    for wallet in [&fee_payer, &owner] {
        svm.airdrop(&wallet.pubkey(), 5 * SOL).map_err(|failed| format!("{:?}", failed.err))?;
    }

    Ok(Setup { svm, fee_payer, owner })
}

fn documents(setup: &Setup, amount: u64) -> Result<Documents, String> {
    let intent = format!(
        r#"{{
  "spec": "sdp-intents@1.0",
  "kind": "intent",
  "interface": "chewing.glass/stake.delegate@^1",
  "implementation": "chewing.glass/stakeProgram.delegate@^1",
  "inputs": {{ "owner": "{}", "validator": "{VOTE}", "amount": "{amount}" }},
  "options": {{ "verifyIntent": false }}
}}"#,
        setup.owner.pubkey(),
    );

    Documents::compile(&[INTERFACE], &[IMPLEMENTATION], &intent, &setup.fee_payer.pubkey())
}

fn stake_address(owner: &Address, index: u8) -> Option<Address> {
    let seed = seed(index);
    let at = stake_account_at(owner, &seed).address().ok()?;

    Some(Address::new_from_array(at.to_bytes()))
}

fn field<const N: usize>(svm: &LiteSVM, address: &Address, offset: usize) -> Option<[u8; N]> {
    let account = svm.get_account(address)?;

    account.data.get(offset..).and_then(|bytes| bytes.first_chunk::<N>()).copied()
}

fn delegate(setup: &mut Setup, amount: u64) -> Result<(), String> {
    let plan = prepare(&setup.svm, &documents(setup, amount)?).map_err(debug)?;
    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug)?;
    setup.svm.expire_blockhash();

    Ok(())
}

#[test]
fn the_owner_delegates_from_a_stake_account_at_its_first_seed() {
    let mut setup = setup().unwrap();
    let owner = setup.owner.pubkey();

    delegate(&mut setup, AMOUNT).unwrap();

    let stake = stake_address(&owner, 0).unwrap();
    assert_eq!(field::<4>(&setup.svm, &stake, 0), Some(STAKE_STATE_STAKE.to_le_bytes()));
    assert_eq!(field::<32>(&setup.svm, &stake, STAKER), Some(owner.to_bytes()));
    assert_eq!(field::<32>(&setup.svm, &stake, WITHDRAWER), Some(owner.to_bytes()));
    assert_eq!(field::<32>(&setup.svm, &stake, VOTER), Some(VOTE.to_bytes()));
    assert_eq!(field::<8>(&setup.svm, &stake, DELEGATED), Some(AMOUNT.to_le_bytes()));
    assert_eq!(setup.svm.get_balance(&owner), Some(5 * SOL - AMOUNT));
}

#[test]
fn a_second_delegation_takes_the_next_seed() {
    let mut setup = setup().unwrap();
    let owner = setup.owner.pubkey();

    delegate(&mut setup, AMOUNT).unwrap();
    delegate(&mut setup, AMOUNT).unwrap();

    assert_eq!(field::<8>(&setup.svm, &stake_address(&owner, 1).unwrap(), DELEGATED), Some(AMOUNT.to_le_bytes()));
}

/// Anyone can send lamports to the owner's next seed address. The build still takes that seed,
/// and the extra lamports join the stake account.
#[test]
fn a_seed_that_someone_funded_still_takes_the_delegation() {
    let mut setup = setup().unwrap();
    let owner = setup.owner.pubkey();
    let funded = stake_address(&owner, 0).unwrap();
    setup.svm.airdrop(&funded, SOL).unwrap();

    delegate(&mut setup, AMOUNT).unwrap();

    assert_eq!(field::<32>(&setup.svm, &funded, VOTER), Some(VOTE.to_bytes()));
    assert!(setup.svm.get_balance(&funded).unwrap() > AMOUNT + SOL);
}

/// A transfer to the planned seed between the plan and the transaction does not change the build.
#[test]
fn a_seed_funded_after_the_plan_does_not_fail_it() {
    let mut setup = setup().unwrap();
    let owner = setup.owner.pubkey();
    let plan = prepare(&setup.svm, &documents(&setup, AMOUNT).unwrap()).map_err(debug).unwrap();
    setup.svm.airdrop(&stake_address(&owner, 0).unwrap(), SOL).unwrap();

    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug).unwrap();

    assert_eq!(field::<32>(&setup.svm, &stake_address(&owner, 0).unwrap(), VOTER), Some(VOTE.to_bytes()));
}

/// The implementation's `applies` check refuses less than the minimum delegation before the
/// builder runs. Without the check, the builder refuses a zero amount itself.
#[test]
fn a_zero_amount_is_refused() {
    let setup = setup().unwrap();

    let refused = prepare(&setup.svm, &documents(&setup, 0).unwrap());
    assert!(matches!(refused, Err(PlanError::Engine(_))), "{:?}", refused.err());

    let minimum = r#",
    { "value": "{inputs.amount}", "atLeast": "1000000000", "message": "the stake program delegates at least 1 SOL" }"#;
    let unchecked = IMPLEMENTATION.replacen(minimum, "", 1);
    assert_ne!(unchecked, IMPLEMENTATION, "the implementation states the minimum");
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/stake.delegate@^1",
  "implementation": "chewing.glass/stakeProgram.delegate@^1",
  "inputs": {{ "owner": "{}", "validator": "{VOTE}", "amount": "0" }}, "options": {{ "verifyIntent": false }} }}"#,
        setup.owner.pubkey(),
    );
    let documents =
        Documents::compile(&[INTERFACE], &[unchecked.as_str()], &intent, &setup.fee_payer.pubkey()).unwrap();
    let result = prepare(&setup.svm, &documents);

    let refusal = Refusal::ZeroAmount;
    let expected = PlanError::Refused { code: refusal.code().into(), message: refusal.message().into() };
    assert_eq!(result.err(), Some(expected));
}

/// The outputs of `stakeProgram.list` for the owner.
fn list(setup: &Setup) -> Result<Vec<u8>, String> {
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/stake.list@^1",
  "implementation": "chewing.glass/stakeProgram.list@^1", "inputs": {{ "owner": "{}" }} }}"#,
        setup.owner.pubkey(),
    );
    let documents = Documents::compile(&[LIST_INTERFACE], &[LIST_IMPLEMENTATION], &intent, &setup.fee_payer.pubkey())?;

    Ok(read(&setup.svm, &documents)?.result.outputs)
}

/// The list holds each delegation at its seed: the account, the vote account, the lamports, and
/// the status, which is `activating` in the epoch of the delegation.
#[test]
fn the_list_holds_each_delegation() {
    let mut setup = setup().unwrap();
    let owner = setup.owner.pubkey();
    delegate(&mut setup, AMOUNT).unwrap();
    delegate(&mut setup, AMOUNT).unwrap();

    let outputs = list(&setup).unwrap();
    let accounts = [0, 1].map(|index| stake_address(&owner, index).unwrap().to_bytes());
    let status = [&10u32.to_le_bytes()[..], b"activating"].concat();
    let expected = [
        &2u32.to_le_bytes()[..],
        &accounts.concat(),
        &2u32.to_le_bytes(),
        &[VOTE.to_bytes(), VOTE.to_bytes()].concat(),
        &2u32.to_le_bytes(),
        &[AMOUNT.to_le_bytes(), AMOUNT.to_le_bytes()].concat(),
        &2u32.to_le_bytes(),
        &[status.clone(), status].concat(),
    ]
    .concat();

    assert_eq!(outputs, expected);
}

#[test]
fn an_owner_with_no_stake_lists_nothing() {
    let setup = setup().unwrap();

    assert_eq!(list(&setup).unwrap(), [0u8; 16]);
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}
