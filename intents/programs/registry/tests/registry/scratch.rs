//! The intent scratch account is the fee payer's PDA, or for an inner begin call a new account that
//! signs. Neither path can take over a wallet that signs the transaction: `end_intent` closes the
//! scratch account to its payer, so a wallet at that place would lose every lamport. A begin call
//! refuses a scratch account that exists, so its bytes always come from that call.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_check_call::check_call::{CheckCall, UncheckedOutputs};
use sdp_intents_planner::{AccountMeta, Instruction, Plan, VerifyError};
use sdp_intents_program_testing::{definitions, prepare, prepare_intents, send_instructions, verify, Documents};
use sdp_intents_spec::scratch::{IntentScratchHeaderV1, INTENT_SCRATCH_DISCRIMINATOR};
use sdp_intents_spec::AccountRole;

use crate::intents::{publish_transfer, spec_address, system_transfer, Published};
use crate::svm::{failure, funded, lamports, send_plan, svm, Failure, SOL};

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

/// A check writes its scratch account at an account that signs only when the account is new. A
/// wallet that signs with lamports is refused, and a new key is accepted.
#[test]
fn a_check_refuses_a_signer_scratch_account_that_holds_lamports() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();
    let before = lamports(&setup.svm, &setup.victim.pubkey());

    let wallet = check_with_scratch(&setup, &plan, &setup.victim.pubkey()).unwrap();
    let signers = [&setup.relay, &setup.victim];
    let failed = send_instructions(&mut setup.svm, &spec_address(&relay), &[wallet], &signers).unwrap_err();
    let code = anchor_lang::Error::from(registry::RegistryError::ScratchNotNew);
    assert!(format!("{failed:?}").contains(&format!("{code:?}")), "{failed:?}");
    setup.svm.expire_blockhash();
    assert_eq!(lamports(&setup.svm, &setup.victim.pubkey()), before);

    let new = Keypair::new();
    let fresh = check_with_scratch(&setup, &plan, &new.pubkey()).unwrap();
    send_instructions(&mut setup.svm, &spec_address(&relay), &[fresh], &[&setup.relay, &new]).unwrap();
}

/// A scratch account that the registry owns, at the relay's PDA, which no begin call of the
/// transaction wrote. `begin_intent` refuses it and leaves it as it is.
#[test]
fn a_begin_call_refuses_a_scratch_account_that_exists() {
    let mut setup = setup().unwrap();
    let relay = setup.relay.pubkey();
    let plan = prepare(&setup.svm, &transfer(&setup, &relay, SOL.div_euclid(10), &relay).unwrap()).unwrap();
    let scratch = registry::state::scratch::scratch_address(&relay).0;
    let header = IntentScratchHeaderV1::new(spec_address(&relay), 0, 0).unwrap();
    let data = [&INTENT_SCRATCH_DISCRIMINATOR[..], bytemuck::bytes_of(&header)].concat();
    let existing = solana_account::Account { lamports: SOL, data, owner: registry::ID, ..Default::default() };
    setup.svm.set_account(scratch, existing.clone()).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap_err();
    assert!(failed.is(registry::RegistryError::ScratchExists), "{failed}");
    assert_eq!(setup.svm.get_account(&scratch), Some(existing));

    setup.svm.set_account(scratch, solana_account::Account::default()).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.relay]).unwrap();
    assert!(setup.svm.get_account(&scratch).is_none_or(|account| account.lamports == 0));
}
