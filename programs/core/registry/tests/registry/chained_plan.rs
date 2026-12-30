//! A flow from its JSON to its bytes and its text, where a stake spends what a swap received. The
//! planner estimates the amount from its simulation. The estimate stays off chain.
#![allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "the fixtures panic like the test that calls them"
)]

use anchor_v2_testing::Signer;
use intents_planner::{
    render_landed_call, AccountMap, AccountMeta, Instruction, LandedCall, LandedCallStep, Plan, PlanRequest, Reviewer,
};
use intents_program_testing::{fetch, prepare_request, Documents};
use intents_render::{bundle_text, MessagePart, StepText};
use intents_spec::registry::checks::BundleForm;
use intents_spec::{AccountRole, Index, Intent, MessageAge, MessageWindow, Now, StatedTimes, UnixSeconds};
use solana_clock::Clock;

use crate::chained_flows::{
    staked_alone, swapped_alone, swapping_owner, Kept, Wallets, JITO_POOL, JITO_SOL, MIN_SWAPPED, NATIVE,
    SOL_USDC_POOL, USDC, USDC_UNIT,
};
use crate::check_render::check_calls;
use crate::intents::{report, spec_address};
use crate::svm::{failure, lamports, Failure};
use crate::vector::own_scope;

/// The input `amount` of the stake.
const STAKE_AMOUNT: u8 = 2;

/// The swap for SOL, then the stake of `amount`, a JSON value.
fn swap_then_stake(wallets: &Wallets, amount: &str) -> String {
    let owner = wallets.owner.pubkey();
    let sold = 100 * USDC_UNIT;

    format!(
        r#"{{
          "spec": "intents@1",
          "kind": "plan",
          "payers": {{ "fee": "{}" }},
          "intents": [
            {{
              "interface": "solana.org/token.swap@^2",
              "implementation": "solana.org/orca.whirlpools.swap.toSol@^2",
              "inputs": {{ "owner": "{owner}", "sell": "{USDC}", "buy": "{NATIVE}", "amount": "{sold}",
                "minOut": "{MIN_SWAPPED}", "pool": "{SOL_USDC_POOL}" }}
            }},
            {{
              "interface": "solana.org/stake.liquid@^2",
              "implementation": "solana.org/splStakePool.liquid@^2",
              "inputs": {{ "owner": "{owner}", "pool": "{JITO_POOL}", "amount": {amount}, "minOut": "1" }}
            }}
          ]
        }}"#,
        wallets.fee_payer.pubkey(),
    )
}

fn now(wallets: &Wallets) -> u64 {
    u64::try_from(wallets.svm.get_sysvar::<Clock>().unix_timestamp).unwrap()
}

/// The plan of `json` with the owner as the principal.
fn planned(wallets: &Wallets, json: &str) -> Result<Plan, Failure> {
    let fee_payer = wallets.fee_payer.pubkey();
    let compiled = wallets.catalog.compile_plan(json).map_err(report)?;
    let documents: Vec<Documents> =
        compiled.intents.into_iter().map(|intent| Documents::from_compiled(intent, &fee_payer)).collect();
    let first = documents.first().ok_or_else(|| failure("no intent".into()))?;
    let request = PlanRequest {
        intents: documents.iter().map(Documents::as_intent).collect(),
        principal: Some(spec_address(&wallets.owner.pubkey())),
        reviewer: Some(spec_address(&wallets.owner.pubkey())),
        issued_at: now(wallets),
        expires_at: Some(now(wallets) + 60),
        ..first.request()
    };

    prepare_request(&wallets.svm, &request, Vec::new()).map_err(|error| failure(error.to_string()))
}

/// The plan's `execute` with the accounts that only its text reads, as a verifier's caller passes it.
fn execute_with_message_accounts(plan: &Plan) -> Instruction {
    let calls = &plan.transaction.instructions;
    let mut execute = calls.iter().find(|call| call.data.starts_with(&intents_spec::EXECUTE)).unwrap().clone();
    let text_accounts = plan.intents.iter().flat_map(|intent| &intent.message_accounts);
    execute
        .accounts
        .extend(text_accounts.map(|address| AccountMeta { address: *address, role: AccountRole::Readonly }));

    execute
}

/// The parts of the text that a reader of the landed `execute` renders from its bytes.
fn landed_parts(wallets: &Wallets, execute: &Instruction) -> Vec<MessagePart> {
    let addresses: Vec<_> = execute.accounts.iter().map(|meta| meta.address).collect();
    let calls = LandedCall::parse(&execute.data, &addresses).unwrap();
    let mut chain = AccountMap::default();

    calls
        .iter()
        .map(|call| loop {
            let principal: Vec<_> = call.principal().into_iter().collect();
            match render_landed_call(&call.without_rent(), &chain, &[], Reviewer::of(&principal)).unwrap() {
                LandedCallStep::Done(rendered) => break rendered.part,
                LandedCallStep::Fetch(missing) => {
                    let fetched = missing.iter().map(|address| fetch(&wallets.svm, address)).collect();
                    chain.insert_fetched(&missing, fetched);
                }
            }
        })
        .collect()
}

fn holds(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

#[test]
fn a_chain_goes_from_json_to_bytes_to_text_without_its_estimate() {
    let mut wallets = swapping_owner().unwrap();
    own_scope::set_defaults(&mut wallets.svm, &["org:solana.org"]).unwrap();
    own_scope::create(&mut wallets.svm, &wallets.fee_payer, &wallets.owner.pubkey()).unwrap();
    let received = swapped_alone(&wallets, MIN_SWAPPED).unwrap();
    let staked = staked_alone(&wallets, received).unwrap();
    let json = swap_then_stake(&wallets, r#"{ "from": { "intent": 0, "output": "received" } }"#);
    let plan = planned(&wallets, &json).unwrap();
    let [swap, stake] = plan.intents.as_slice() else { panic!("two intents") };
    let execute = execute_with_message_accounts(&plan);

    let [amount] = stake.chained.as_slice() else { panic!("one chained input") };
    assert_eq!(
        (amount.estimate, amount.input.as_str(), amount.output.as_str()),
        (u128::from(received), "amount", "received")
    );
    assert!(swap.chained.is_empty());

    let [minted] = stake.measured_mints.as_slice() else { panic!("one measured output") };
    assert_eq!(minted.mint, spec_address(&JITO_SOL), "no input of the stake states the mint");

    let stated = Intent::parse(&stake.intent).unwrap();
    assert_eq!(stake.intent[stated.input_range(Index::new(STAKE_AMOUNT)).unwrap()], [0; 8]);
    for bytes in [&stake.intent, &execute.data] {
        assert!(!holds(bytes, &received.to_le_bytes()), "the signed bytes hold the estimate");
    }

    let amount = received.to_string();
    let digits = amount.trim_end_matches('0');
    let stake_text = stake.part.text();
    let printed = [&plan.message, &stake_text, &stake.display].into_iter().chain(&stake.guarantees);
    for text in printed {
        let text_digits: String = text.chars().filter(|character| character.is_ascii_digit()).collect();
        assert!(!text_digits.contains(digits), "{text}");
    }
    assert!(stake_text.contains("{step 1 received}"), "{stake_text}");

    let parts = [swap, stake].map(|intent| intent.part.clone());
    assert_eq!(landed_parts(&wallets, &execute), parts);
    let steps = parts.each_ref().map(|part| StepText { part, rent: None });
    let now = now(&wallets);
    let window = MessageWindow::new(
        StatedTimes { issued_at: UnixSeconds(now), expires_at: UnixSeconds(now + 60) },
        Now(UnixSeconds(now)),
        MessageAge::DEFAULT,
    )
    .unwrap();
    let owner = wallets.owner.pubkey();
    let text = bundle_text(&steps, None, window).unwrap();
    let calls = [&execute].into_iter();
    check_calls(&mut wallets.svm, &wallets.fee_payer, &owner, calls, BundleForm::Steps, &text).unwrap();

    let before = lamports(&wallets.svm, &owner);
    wallets.send("planned swap then stake", &plan, Kept::Yes).unwrap();
    assert_eq!((lamports(&wallets.svm, &owner), wallets.holding(&JITO_SOL)), (before, staked));
}
