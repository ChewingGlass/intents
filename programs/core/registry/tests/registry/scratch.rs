//! The intent scratch account is the fee payer's PDA, or for an inner begin call a new account that
//! signs. Neither path can take over a wallet that signs the transaction: `end_intent` closes the
//! scratch account to its payer, so a wallet at that place would lose every lamport. A begin call
//! refuses a scratch account that a begin call of its slot wrote, so its bytes always come from that
//! call. It closes one from an earlier slot to its payer, so no scratch account stops a PDA for
//! longer than one slot.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_check_call::check_call::{CheckCall, UncheckedOutputs};
use intents_planner::{AccountMeta, Instruction, Plan, VerifyError};
use intents_program_testing::{definitions, prepare, prepare_intents, send_instructions, verify, Documents};
use intents_spec::registry::scratch::{IntentScratchHeaderV1, INTENT_SCRATCH_DISCRIMINATOR};
use intents_spec::AccountRole;

use crate::intents::{publish_transfer, spec_address, system_transfer, Published};
use crate::svm::{failure, funded, lamports, send, send_plan, svm, Failure, SOL};

/// `begin_intent` names the scratch account at account 7, `end_intent` at account 1, and
/// `begin_inner_intent` at account 6.
const BEGIN_SCRATCH: usize = 7;
const END_SCRATCH: usize = 1;
const INNER_SCRATCH: usize = 6;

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
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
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

/// The plan with the scratch account of its segment `segment` moved to `account`, in `begin_intent`
/// and in `end_intent`.
fn scratch_at(plan: &Plan, segment: usize, account: &Address) -> Result<Plan, Failure> {
    let mut changed = plan.clone();
    let intent = plan.intents.get(segment).ok_or_else(|| failure(format!("no segment {segment}")))?;
    let begin = intent.verify.ok_or_else(|| failure("no begin_intent".into()))?;
    let meta = AccountMeta { address: spec_address(account), role: AccountRole::Writable };
    let instructions = &mut changed.transaction.instructions;
    *account_at(instructions, begin, BEGIN_SCRATCH)? = meta;
    *account_at(instructions, intent.span.end, END_SCRATCH)? = meta;

    Ok(changed)
}

/// A relay pays for its own transfer, and a wallet signs the transaction for an instruction outside
/// the segment. Its wallet as the relay's scratch account fails onchain, and the signer's verifier
/// refuses it, so the wallet keeps its lamports.
#[test]
fn scratch_at_a_signer_wallet_is_refused() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let victim = setup.victim.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();
    let mut attack = scratch_at(&plan, 0, &victim).unwrap();
    attack.transaction.instructions.insert(0, system_transfer(&victim, &relay, 1));
    let before = lamports(&setup.svm, &victim);

    assert!(matches!(verify(&setup.svm, &attack.transaction), Err(VerifyError::WrongScratch(_))));
    let failed = send_plan(&mut setup.svm, &attack, &[&setup.relay, &setup.victim]).unwrap_err();
    assert!(failed.error.contains("InvalidSeeds"), "{failed}");
    assert_eq!(lamports(&setup.svm, &victim), before);

    send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap();
}

/// The victim's honest transfer is the first segment, so the victim signs. The relay's second
/// segment names the victim as its scratch account. It fails onchain, and the verifier refuses it.
#[test]
fn scratch_at_a_signer_of_another_segment_is_refused() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let victim = setup.victim.pubkey();
    let honest = transfer(&setup, &victim, SOL, &relay).unwrap();
    let relays_own = transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap();
    let plan = prepare_intents(&setup.svm, &[&honest, &relays_own]).unwrap();
    let attack = scratch_at(&plan, 1, &victim).unwrap();
    let signers = [&setup.relay, &setup.victim];
    let before = lamports(&setup.svm, &victim);

    assert!(matches!(verify(&setup.svm, &attack.transaction), Err(VerifyError::WrongScratch(_))));
    let failed = send_plan(&mut setup.svm, &attack, &signers).unwrap_err();
    assert!(failed.error.contains("InvalidSeeds"), "{failed}");
    assert_eq!(lamports(&setup.svm, &victim), before);

    verify(&setup.svm, &plan.transaction).unwrap();
    send_plan(&mut setup.svm, &plan, &signers).unwrap();
    assert_eq!(lamports(&setup.svm, &victim), before - SOL);
}

/// The relay's `begin_inner_intent` with its scratch account at `scratch`, which signs.
fn check_with_scratch(setup: &Setup, plan: &Plan, scratch: &Address) -> Result<Instruction, Failure> {
    let relay = spec_address(&setup.relay.pubkey());
    let intent = plan.intents.first().ok_or_else(|| failure("no intent".into()))?;
    let call = CheckCall::from_plan(plan, &intent.message_accounts, &relay).map_err(failure)?;
    let mut instruction = call.instruction(UncheckedOutputs::Allowed);
    let signer = AccountMeta { address: spec_address(scratch), role: AccountRole::WritableSigner };
    *account_at(std::slice::from_mut(&mut instruction), 0, INNER_SCRATCH)? = signer;

    Ok(instruction)
}

/// `begin_inner_intent` runs only by CPI, from a program that runs its instructions and then calls
/// `end_intent`. At the top level it is refused, even with a new scratch account.
#[test]
fn a_top_level_begin_inner_intent_is_refused() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();

    let new = Keypair::new();
    let fresh = check_with_scratch(&setup, &plan, &new.pubkey()).unwrap();
    let failed = send_instructions(&mut setup.svm, &spec_address(&relay), &[fresh], &[&setup.relay, &new]).unwrap_err();
    let code = anchor_lang::Error::from(registry::RegistryError::InnerIntentAtTopLevel);
    assert!(format!("{failed:?}").contains(&format!("{code:?}")), "{failed:?}");
    assert_eq!(lamports(&setup.svm, &new.pubkey()), 0);
}

/// A scratch account at the relay's PDA that the registry owns and that no begin call of the
/// transaction wrote. Its header names `payer` and `slot`, and it holds `lamports`.
fn left_open(payer: &Address, slot: u64, guards: &[u8], lamports: u64) -> Result<solana_account::Account, Failure> {
    let header = IntentScratchHeaderV1::new(spec_address(payer), slot, guards.len(), 0)
        .ok_or_else(|| failure("the guards are too long".into()))?;
    let data = [&INTENT_SCRATCH_DISCRIMINATOR[..], bytemuck::bytes_of(&header), guards].concat();

    Ok(solana_account::Account { lamports, data, owner: registry::ID, ..Default::default() })
}

fn current_slot(setup: &Setup) -> u64 {
    setup.svm.get_sysvar::<solana_clock::Clock>().slot
}

/// A begin call of the slot that wrote a scratch account refuses it and leaves it as it is.
#[test]
fn a_begin_call_refuses_a_scratch_account_of_its_own_slot() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();
    let scratch = registry::state::scratch::scratch_address(&relay).unwrap().0;
    let existing = left_open(&relay, current_slot(&setup), &[], SOL).unwrap();
    setup.svm.set_account(scratch, existing.clone()).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap_err();
    assert!(failed.is(registry::RegistryError::ScratchExists), "{failed}");
    assert_eq!(setup.svm.get_account(&scratch), Some(existing));

    setup.svm.set_account(scratch, solana_account::Account::default()).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap();
    assert!(setup.svm.get_account(&scratch).is_none_or(|account| account.lamports == 0));
}

/// The victim sends its own transfer, and the relay pays the fee. The relay's scratch account of an
/// earlier slot goes back to the relay, the payer that its header records, with every lamport. The
/// victim pays only its transfer.
#[test]
fn a_begin_call_closes_a_stale_scratch_account_to_its_recorded_payer() {
    let mut setup = setup().unwrap();
    let (relay, victim) = (setup.relay.pubkey(), setup.victim.pubkey());
    let plan = prepare(&setup.svm, &transfer(&setup, &victim, SOL, &relay).unwrap()).unwrap();
    let scratch = registry::state::scratch::scratch_address(&relay).unwrap().0;
    let slot = current_slot(&setup);
    setup.svm.set_account(scratch, left_open(&relay, slot, b"guards", SOL).unwrap()).unwrap();
    setup.svm.warp_to_slot(slot + 1);
    let (relay_before, victim_before) = (lamports(&setup.svm, &relay), lamports(&setup.svm, &victim));

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.relay, &setup.victim]).unwrap();
    assert_eq!(lamports(&setup.svm, &relay), relay_before + SOL - sent.fee);
    assert_eq!(lamports(&setup.svm, &victim), victim_before - SOL);
    assert!(setup.svm.get_account(&scratch).is_none_or(|account| account.lamports == 0));
}

/// A stale scratch account whose header names another payer than the PDA's cannot come from a
/// begin call, and no begin call pays it to the caller.
#[test]
fn a_stale_scratch_account_of_another_payer_is_refused() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();
    let scratch = registry::state::scratch::scratch_address(&relay).unwrap().0;
    let slot = current_slot(&setup);
    let other = left_open(&Address::new_unique(), slot, &[], SOL).unwrap();
    setup.svm.set_account(scratch, other.clone()).unwrap();
    setup.svm.warp_to_slot(slot + 1);

    let failed = send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap_err();
    assert!(failed.is(registry::RegistryError::WrongAccount), "{failed}");
    assert_eq!(setup.svm.get_account(&scratch), Some(other));
}

/// A sender can leave a scratch account whose guards `end_intent` never accepts. It stops the
/// payer's begin calls for the rest of its slot, and the first begin call of a later slot closes it.
#[test]
fn a_scratch_account_whose_guards_fail_stops_its_pda_for_one_slot_at_most() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();
    let scratch = registry::state::scratch::scratch_address(&relay).unwrap().0;
    let slot = current_slot(&setup);
    let failing = left_open(&relay, slot, b"no guards parse from these bytes", SOL).unwrap();
    setup.svm.set_account(scratch, failing.clone()).unwrap();

    let end = anchor_lang::solana_program::instruction::Instruction {
        program_id: registry::ID,
        accounts: vec![
            anchor_lang::solana_program::instruction::AccountMeta::new(relay, false),
            anchor_lang::solana_program::instruction::AccountMeta::new(scratch, false),
        ],
        data: intents_spec::END_INTENT.to_vec(),
    };
    let failed = send(&mut setup.svm, &[end], &[&setup.relay]).unwrap_err();
    assert!(failed.is(registry::RegistryError::PostconditionFailed), "{failed}");
    let failed = send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap_err();
    assert!(failed.is(registry::RegistryError::ScratchExists), "{failed}");
    assert_eq!(setup.svm.get_account(&scratch), Some(failing));

    setup.svm.warp_to_slot(slot + 1);
    send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap();
    assert!(setup.svm.get_account(&scratch).is_none_or(|account| account.lamports == 0));
}
