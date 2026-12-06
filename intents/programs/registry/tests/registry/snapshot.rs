//! The guard snapshot is the fee payer's PDA, or for a check a new account that signs. Neither path
//! can take over a wallet that signs the transaction: `assert_intent` closes the snapshot to its
//! payer, so a wallet at that place would lose every lamport.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_check_call::check_call::{CheckCall, CheckInstruction};
use sdp_intents_planner::{AccountMeta, Instruction, Plan, VerifyError};
use sdp_intents_program_testing::{definitions, prepare, prepare_intents, send_instructions, verify, Documents};
use sdp_intents_spec::AccountRole;

use crate::intents::{publish_transfer, spec_address, system_transfer, Published};
use crate::svm::{failure, funded, lamports, send_plan, svm, Failure, SOL};

/// `verify_intent` names the snapshot at account 7, and `assert_intent` at account 1.
const VERIFY_SNAPSHOT: usize = 7;
const ASSERT_SNAPSHOT: usize = 1;
/// A check's six fixed accounts come before the snapshot account and the System program.
const CHECK_FIXED_ACCOUNTS: usize = 6;
/// The guard place in the segment layout, after the rent cap and the two counts. 1 is the snapshot
/// account.
const GUARD_PLACE: usize = 10;
const SNAPSHOT_ACCOUNT: u8 = 1;

struct Setup {
    svm: LiteSVM,
    published: Published,
    relay: Keypair,
    victim: Keypair,
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, definitions::SYSTEM_TRANSFER, true)?;
    let relay = funded(&mut svm, SOL)?;
    let victim = funded(&mut svm, 7 * SOL)?;

    Ok(Setup { svm, published, relay, victim })
}

/// A guarded SOL transfer of `amount` from `from`, which `fee_payer` pays for.
fn transfer(setup: &Setup, from: &Address, amount: u64, fee_payer: &Address) -> Result<Documents, Failure> {
    let to = Address::new_unique();
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/system.token.transfer@^1",
  "inputs": {{ "from": "{from}", "to": "{to}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }} }}"#
    );

    setup.published.compile(&intent, fee_payer)
}

fn account_at(instructions: &mut [Instruction], position: usize, account: usize) -> Result<&mut AccountMeta, Failure> {
    instructions
        .get_mut(position)
        .and_then(|instruction| instruction.accounts.get_mut(account))
        .ok_or_else(|| failure(format!("no account {account} at instruction {position}")))
}

/// The plan with the snapshot of its segment `segment` moved to `account`, in `verify_intent` and in
/// `assert_intent`.
fn snapshot_at(plan: &Plan, segment: usize, account: &Address) -> Result<Plan, Failure> {
    let mut changed = plan.clone();
    let intent = plan.intents.get(segment).ok_or_else(|| failure(format!("no segment {segment}")))?;
    let verify = intent.verify.ok_or_else(|| failure("no verify_intent".into()))?;
    let meta = AccountMeta { address: spec_address(account), role: AccountRole::Writable };
    let instructions = &mut changed.transaction.instructions;
    *account_at(instructions, verify, VERIFY_SNAPSHOT)? = meta;
    *account_at(instructions, intent.span.end, ASSERT_SNAPSHOT)? = meta;

    Ok(changed)
}

/// A relay pays for its own transfer, and a wallet signs the transaction for an instruction outside
/// the segment. Its wallet as the relay's snapshot fails onchain, and the signer's verifier refuses
/// it, so the wallet keeps its lamports.
#[test]
fn snapshot_at_a_signer_wallet_is_refused() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let victim = setup.victim.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();
    let mut attack = snapshot_at(&plan, 0, &victim).unwrap();
    attack.transaction.instructions.insert(0, system_transfer(&victim, &relay, 1));
    let before = lamports(&setup.svm, &victim);

    assert!(matches!(verify(&setup.svm, &attack.transaction), Err(VerifyError::WrongSnapshot(_))));
    let failed = send_plan(&mut setup.svm, &attack, &[&setup.relay, &setup.victim]).unwrap_err();
    assert!(failed.error.contains("InvalidSeeds"), "{failed}");
    assert_eq!(lamports(&setup.svm, &victim), before);

    send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap();
}

/// The victim's honest transfer is the first segment, so the victim signs. The relay's second
/// segment names the victim as its snapshot. It fails onchain, and the verifier refuses it.
#[test]
fn snapshot_at_a_signer_of_another_segment_is_refused() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let victim = setup.victim.pubkey();
    let honest = transfer(&setup, &victim, SOL, &relay).unwrap();
    let relays_own = transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap();
    let plan = prepare_intents(&setup.svm, &[&honest, &relays_own]).unwrap();
    let attack = snapshot_at(&plan, 1, &victim).unwrap();
    let signers = [&setup.relay, &setup.victim];
    let before = lamports(&setup.svm, &victim);

    assert!(matches!(verify(&setup.svm, &attack.transaction), Err(VerifyError::WrongSnapshot(_))));
    let failed = send_plan(&mut setup.svm, &attack, &signers).unwrap_err();
    assert!(failed.error.contains("InvalidSeeds"), "{failed}");
    assert_eq!(lamports(&setup.svm, &victim), before);

    verify(&setup.svm, &plan.transaction).unwrap();
    send_plan(&mut setup.svm, &plan, &signers).unwrap();
    assert_eq!(lamports(&setup.svm, &victim), before - SOL);
}

/// The relay's `check_intent` with its guards in the snapshot account at `snapshot`, which signs.
fn check_with_snapshot(setup: &Setup, plan: &Plan, snapshot: &Address) -> Result<Instruction, Failure> {
    let relay = spec_address(&setup.relay.pubkey());
    let call = CheckCall::from_plan(plan, CheckInstruction::CheckIntent, &[], &relay).map_err(failure)?;
    let mut data = call.data;
    let after_vectors = (0..4).try_fold(8usize, |at, _| {
        let len = data.get(at..)?.first_chunk::<4>().map(|len| u32::from_le_bytes(*len))?;
        at.checked_add(4)?.checked_add(usize::try_from(len).ok()?)
    });
    let place = after_vectors
        .and_then(|layout| data.get_mut(layout.checked_add(GUARD_PLACE)?))
        .ok_or_else(|| failure("the check's data is short".into()))?;
    *place = SNAPSHOT_ACCOUNT;

    let mut accounts = call.accounts;
    let snapshot = AccountMeta { address: spec_address(snapshot), role: AccountRole::WritableSigner };
    let system = AccountMeta { address: sdp_intents_spec::Address([0; 32]), role: AccountRole::Readonly };
    accounts.splice(CHECK_FIXED_ACCOUNTS..CHECK_FIXED_ACCOUNTS, [snapshot, system]);

    Ok(Instruction { program: spec_address(&registry::ID), accounts, data })
}

/// A check writes its guards to a snapshot account that signs only when the account is new. A
/// wallet that signs with lamports is refused, and a new key is accepted.
#[test]
fn a_check_refuses_a_signer_snapshot_that_holds_lamports() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();
    let before = lamports(&setup.svm, &setup.victim.pubkey());

    let wallet = check_with_snapshot(&setup, &plan, &setup.victim.pubkey()).unwrap();
    let signers = [&setup.relay, &setup.victim];
    let failed = send_instructions(&mut setup.svm, &spec_address(&relay), &[wallet], &signers).unwrap_err();
    let code = anchor_lang::Error::from(registry::RegistryError::SnapshotNotNew);
    assert!(format!("{failed:?}").contains(&format!("{code:?}")), "{failed:?}");
    setup.svm.expire_blockhash();
    assert_eq!(lamports(&setup.svm, &setup.victim.pubkey()), before);

    let new = Keypair::new();
    let fresh = check_with_snapshot(&setup, &plan, &new.pubkey()).unwrap();
    send_instructions(&mut setup.svm, &spec_address(&relay), &[fresh], &[&setup.relay, &new]).unwrap();
}
