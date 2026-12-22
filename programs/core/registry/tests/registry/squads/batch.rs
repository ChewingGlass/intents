//! A Squads batch: a member creates it, adds transactions, opens it for votes, votes once on all of
//! them, and executes them one at a time. The texts and the checks are those of a single proposal.

use core::num::NonZeroU64;

use anchor_v2_testing::Signer;

use super::new_account::{
    account_inputs, ephemeral_signer, publish_account_create, ACCOUNT_CREATE, LAMPORTS, OWNER, SYSTEM_ACCOUNT_CREATE,
};
use super::*;
use crate::svm::send_plan;
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};
use crate::vector::scope::entry;

pub(super) const BATCH: u64 = NEXT_INDEX;
const AMOUNT: u64 = 250_000;
const TOKEN_ACCOUNT_LEN: usize = 165;
const RELAY_FEE: NonZeroU64 = NonZeroU64::new(5_000).unwrap();
/// The most bytes of a v1 transaction.
const TRANSACTION_LIMIT: usize = 4_096;

/// The outputs of the `multisig.batch` read. The `execute` of an unchecked transaction is empty.
pub(super) struct BatchRead {
    next_number: u32,
    pub(super) executes: Vec<Vec<u8>>,
    next_execution: u32,
    next_execute: Vec<u8>,
}

impl BatchRead {
    pub(super) fn of(setup: &Setup) -> Result<Self, Failure> {
        let inputs = format!(r#"{{ "multisig": "{}", "transactionIndex": "{BATCH}" }}"#, setup.multisig);
        let intent = crate::intents::intent_text("multisig.batch", "squads.v4.batch", &inputs);
        let documents = intents_program_testing::Documents::compile(
            &[&read("interfaces/multisig.batch")?],
            &[&read("implementations/squads.v4.batch")?],
            &intent,
            &setup.proposer.pubkey(),
        )
        .map_err(failure)?;
        let outputs = intents_program_testing::read(&setup.svm, &documents).map_err(failure)?.result.outputs;

        Self::parse(&outputs).ok_or_else(|| failure("the read's outputs end too soon".to_owned()))
    }

    fn parse(outputs: &[u8]) -> Option<Self> {
        let (next_number, rest) = outputs.split_first_chunk()?;
        let (count, mut rest) = rest.split_first_chunk()?;
        let executes = (0..u32::from_le_bytes(*count))
            .map(|_| {
                let (execute, after) = checked::borsh_vec(rest)?;
                rest = after;

                Some(execute.to_vec())
            })
            .collect::<Option<_>>()?;
        let (next_execution, rest) = rest.split_first_chunk()?;
        let (next_execute, _) = checked::borsh_vec(rest)?;

        Some(Self {
            next_number: u32::from_le_bytes(*next_number),
            executes,
            next_execution: u32::from_le_bytes(*next_execution),
            next_execute: next_execute.to_vec(),
        })
    }

    /// The `execute` of each checked transaction, which a vote on the batch states.
    fn checked(&self) -> Vec<Vec<u8>> {
        self.executes.iter().filter(|execute| !execute.is_empty()).cloned().collect()
    }
}

/// One action on the batch. `inputs` are its JSON members after the member, the multisig and the
/// index, each after a comma. `executes` are the stored calls that its text shows.
pub(super) struct Action {
    name: &'static str,
    inputs: String,
    pub(super) executes: Vec<Vec<u8>>,
}

impl Action {
    pub(super) fn plain(name: &'static str) -> Self {
        Self { name, inputs: String::new(), executes: Vec::new() }
    }

    /// The addition of `transaction`, from [`stated_text`], as number `number`.
    pub(super) fn add(number: u32, transaction: &str, options: &ProposalOptions) -> Self {
        let options = options.json();
        let inputs = format!(r#", "transactionNumber": {number}, "transaction": {transaction}{options}"#);

        Self { inputs, ..Self::plain("addToBatch") }
    }

    pub(super) fn approve(setup: &Setup) -> Result<Self, Failure> {
        Ok(Self { executes: BatchRead::of(setup)?.checked(), ..Self::plain("approveBatch") })
    }

    pub(super) fn execute(number: u32, execute: Vec<u8>) -> Self {
        let inputs = format!(r#", "transactionNumber": {number}"#);

        Self { inputs, executes: vec![execute], ..Self::plain("executeBatch") }
    }

    pub(super) fn execute_next(setup: &Setup) -> Result<Self, Failure> {
        let batch = BatchRead::of(setup)?;

        Ok(Self::execute(batch.next_execution, batch.next_execute))
    }

    pub(super) fn plan(&self, setup: &Setup, fee_payer: &Address) -> Result<Plan, Failure> {
        let inputs = format!(
            r#"{{ "member": "{}", "multisig": "{}", "transactionIndex": "{BATCH}"{} }}"#,
            setup.voter, setup.multisig, self.inputs,
        );
        let interface = format!("multisig.{}", self.name);
        let implementation = format!("squads.v4.{}", self.name);
        let mut catalog = catalog(&setup.organization);
        let vote = [read("interfaces/multisig.reject")?, read("implementations/squads.v4.reject")?];

        for stated in [definitions::TOKEN_TRANSFER, ACCOUNT_CREATE, &vote[0]] {
            catalog.compile_interface(stated).map_err(report)?;
        }

        for stated in [definitions::SYSTEM_TRANSFER, definitions::SPL_TOKEN_TRANSFER, SYSTEM_ACCOUNT_CREATE, &vote[1]] {
            catalog.compile_implementation(stated).map_err(report)?;
        }

        catalog.compile_interface(&read(&format!("interfaces/{interface}"))?).map_err(report)?;
        catalog.compile_implementation(&read(&format!("implementations/{implementation}"))?).map_err(report)?;
        let intent = crate::intents::intent_text(&interface, &implementation, &inputs);
        let documents = Documents::from_compiled(catalog.compile_intent(&intent).map_err(report)?, fee_payer);

        prepare_for_voter(setup, &documents, &self.executes)
    }
}

/// A send of [`AMOUNT`] of a new mint from the vault to a new owner, who has no token account.
struct TokenSend {
    mint: Address,
    to: Address,
}

impl TokenSend {
    fn funded(setup: &mut Setup) -> Result<Self, Failure> {
        let (mint, vault) = (Address::new_unique(), setup.vault);
        set_mint(&mut setup.svm, &mint, 6)?;
        set_token_account(&mut setup.svm, &associated_token_account(&vault, &mint), &mint, &vault, AMOUNT)?;

        Ok(Self { mint, to: Address::new_unique() })
    }

    fn text(&self, setup: &Setup) -> String {
        let inputs = format!(
            r#"{{ "from": "{}", "to": "{}", "mint": "{}", "amount": "{AMOUNT}" }}"#,
            setup.vault, self.to, self.mint
        );

        stated_text("token.transfer", "splToken.transfer", &inputs)
    }

    fn received(&self, setup: &Setup) -> Option<u64> {
        token_amount(&setup.svm, &associated_token_account(&self.to, &self.mint))
    }
}

/// The options of an addition whose vault pays for one new token account.
fn token_options(setup: &Setup) -> ProposalOptions {
    ProposalOptions {
        expires_at: Some(1_900_000_000),
        rent_cap: Some(setup.svm.minimum_balance_for_rent_exemption(TOKEN_ACCOUNT_LEN)),
        ..ProposalOptions::default()
    }
}

/// Lands `action` by the keypair member, which pays its own fee.
pub(super) fn land(setup: &mut Setup, member: &Keypair, action: &Action) -> Result<Plan, Failure> {
    let plan = action.plan(setup, &member.pubkey())?;
    send_plan(&mut setup.svm, &plan, &[member])?;

    Ok(plan)
}

impl Member {
    pub(super) fn plan_batch(&mut self, action: &Action) -> Result<Plan, Failure> {
        let fee_payer = self.payer().pubkey();

        action.plan(&self.squads, &fee_payer)
    }

    /// Lands `action`, prints what it costs, and returns the text that the owner signed. LiteSVM takes
    /// a transaction of any size, so this checks the size.
    pub(super) fn land_batch(&mut self, action: &Action) -> Result<String, Failure> {
        let plan = self.plan_batch(action)?;
        let text = self.text(&plan)?;
        let instructions = self.signed(&plan)?;
        let size = crate::vector::sizes(&self.payer(), &instructions).map_err(failure)?.transaction;

        if size > TRANSACTION_LIMIT {
            return Err(failure(format!("{}: {size} bytes", action.name)));
        }

        let sent = self.send(&instructions)?;
        crate::vector::report(action.name, &self.payer(), &instructions, &sent).map_err(failure)?;

        Ok(text)
    }
}

/// A relayed Vector member's open batch of `count` token sends.
fn open_token_batch(scoping: Scoping, count: u32) -> Result<(Member, Vec<TokenSend>), Failure> {
    let mut member = Member::new(scoping)?;
    member.pay_relay_fee(Some(RELAY_FEE));
    member.land_batch(&Action::plain("createBatch"))?;
    let sends = (1..=count)
        .map(|number| {
            assert_eq!(BatchRead::of(&member.squads)?.next_number, number);
            let send = TokenSend::funded(&mut member.squads)?;
            let add = Action::add(number, &send.text(&member.squads), &token_options(&member.squads));
            member.land_batch(&add)?;

            Ok(send)
        })
        .collect::<Result<_, Failure>>()?;
    member.land_batch(&Action::plain("activateBatch"))?;

    Ok((member, sends))
}

/// Votes on three token sends, then executes each one.
fn vote_on_three_token_sends(scoping: Scoping) -> Result<(), Failure> {
    let (mut member, sends) = open_token_batch(scoping, 3)?;

    let approve = Action::approve(&member.squads)?;
    let text = member.land_batch(&approve)?;
    assert!(Setup::fits_a_ledger(&text), "{} bytes: {text}", text.len());
    assert!(sends.iter().all(|send| text.contains(&send.to.to_string())), "{text}");
    assert_eq!(proposal_status(&member.squads, BATCH), Some(APPROVED));

    for (number, send) in (1..).zip(&sends) {
        assert_eq!(send.received(&member.squads), None);
        let execute = Action::execute_next(&member.squads)?;
        let text = member.land_batch(&execute)?;
        assert!(text.contains(&format!("execute tx {number} of batch {BATCH} of")), "{text}");
        assert_eq!(send.received(&member.squads), Some(AMOUNT));
    }

    assert_eq!(BatchRead::of(&member.squads)?.next_execution, 0);
    assert_eq!(proposal_status(&member.squads, BATCH), Some(EXECUTED));

    Ok(())
}

#[test]
fn a_vector_member_votes_once_on_three_token_sends_and_executes_each() {
    vote_on_three_token_sends(Scoping::Open).unwrap();
}

#[test]
fn a_scoped_vector_member_votes_once_on_three_token_sends() {
    vote_on_three_token_sends(Scoping::Scope(vec![entry("org:chewing.glass", vec![])])).unwrap();
}

#[test]
fn an_ml_dsa_44_member_votes_once_on_three_token_sends() {
    vote_on_three_token_sends(Scoping::MlDsa44).unwrap();
}

#[test]
fn a_vote_on_four_token_sends_is_refused_when_it_is_planned() {
    let (mut member, _) = open_token_batch(Scoping::Open, 4).unwrap();

    let approve = Action::approve(&member.squads).unwrap();
    let refused = member.plan_batch(&approve).unwrap_err();
    assert!(refused.error.contains("MessageTooLong"), "{refused}");
}

/// Squads derives the new accounts of every transaction from the batch, so the second transaction
/// makes the account at the batch's ephemeral signer 0, and a third one cannot make another.
#[test]
fn one_transaction_of_a_batch_makes_a_new_account() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    publish_account_create(&mut setup).unwrap();
    let account = ephemeral_signer(&setup, BATCH).unwrap();
    let create =
        stated_text("account.create", "system.account.create", &account_inputs(&setup.vault, &account, &OWNER));
    let transfer = attacks::transfer_text(&setup, SOL);
    let options = ProposalOptions::default();

    land(&mut setup, &member, &Action::plain("createBatch")).unwrap();
    land(&mut setup, &member, &Action::add(1, &transfer, &options)).unwrap();
    land(&mut setup, &member, &Action::add(2, &create, &options)).unwrap();
    let refused = Action::add(3, &create, &options).plan(&setup, &member.pubkey()).unwrap_err();
    assert!(refused.to_string().contains("secondNewAccounts"), "{refused}");

    land(&mut setup, &member, &Action::plain("activateBatch")).unwrap();
    let approve = Action::approve(&setup).unwrap();
    land(&mut setup, &member, &approve).unwrap();

    for _ in 1..=2 {
        let execute = Action::execute_next(&setup).unwrap();
        land(&mut setup, &member, &execute).unwrap();
    }

    let created = setup.svm.get_account(&account).unwrap();
    assert_eq!((created.lamports, created.owner), (LAMPORTS, OWNER));
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// `multisig.reject` and `multisig.cancel` name a proposal by its index alone, so they vote on a
/// batch as on a single transaction.
#[test]
fn a_member_rejects_a_batch_and_cancels_an_approved_one() {
    for (approved, vote, status) in [(false, "reject", REJECTED), (true, "cancel", CANCELLED)] {
        let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
        let add = Action::add(1, &attacks::transfer_text(&setup, SOL), &ProposalOptions::default());

        for action in [Action::plain("createBatch"), add, Action::plain("activateBatch")] {
            land(&mut setup, &member, &action).unwrap();
        }

        if approved {
            let approve = Action::approve(&setup).unwrap();
            land(&mut setup, &member, &approve).unwrap();
        } else {
            let proposer = setup.proposer.insecure_clone();
            let first = squads::reject(&spec_address(&setup.multisig), BATCH, &spec_address(&proposer.pubkey()));
            send(&mut setup.svm, &proposer, &[first.unwrap()], &[&proposer]).unwrap();
        }

        land(&mut setup, &member, &Action::plain(vote)).unwrap();
        assert_eq!(proposal_status(&setup, BATCH), Some(status), "{vote}");
    }
}
