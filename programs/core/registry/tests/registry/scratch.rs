//! An inner begin call takes a new account that signs as its intent scratch account. It runs only by
//! CPI, from a program that runs the intent's instructions and then calls `end_intent`.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_check_call::check_call::{CheckCall, UncheckedOutputs};
use intents_planner::{AccountMeta, Instruction, Plan};
use intents_program_testing::{definitions, prepare, send_instructions, Documents};
use intents_spec::AccountRole;

use crate::intents::{publish_transfer, spec_address, Published};
use crate::svm::{failure, funded, lamports, svm, Failure, SOL};

/// `begin_inner_intent` names the scratch account at account 6.
const INNER_SCRATCH: usize = 6;

struct Setup {
    svm: LiteSVM,
    published: Published,
    relay: Keypair,
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, definitions::SYSTEM_TRANSFER, true)?;
    let relay = funded(&mut svm, SOL)?;

    Ok(Setup { svm, published, relay })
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
