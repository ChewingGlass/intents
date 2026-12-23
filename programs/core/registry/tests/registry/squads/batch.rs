//! A Squads batch: a member creates it, adds transactions, opens it for votes, votes once on all of
//! them, and executes them one at a time. The texts and the checks are those of a single proposal.

use core::num::NonZeroU64;
use core::ops::RangeInclusive;

use anchor_v2_testing::Signer;

use super::new_account::{
    account_inputs, ephemeral_signer, publish_account_create, ACCOUNT_CREATE, LAMPORTS, OWNER, SYSTEM_ACCOUNT_CREATE,
};
use super::*;
use crate::svm::send_plan;
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};
use crate::vector::scope::entry;

pub(super) const BATCH: u64 = NEXT_INDEX;
pub(super) const AMOUNT: u64 = 250_000;
const TOKEN_ACCOUNT_LEN: usize = 165;
pub(super) const RELAY_FEE: NonZeroU64 = NonZeroU64::new(5_000).unwrap();
/// The most bytes of a v1 transaction.
pub(super) const TRANSACTION_LIMIT: usize = 4_096;

/// The outputs of the `multisig.batch` read for the setup's voter.
pub(super) struct BatchRead {
    next_number: u32,
    next_execution: u32,
    pub(super) next_review: u32,
}

impl BatchRead {
    pub(super) fn of(setup: &Setup) -> Result<Self, Failure> {
        let inputs = format!(
            r#"{{ "member": "{}", "multisig": "{}", "transactionIndex": "{BATCH}" }}"#,
            setup.voter, setup.multisig
        );
        let outputs = read_outputs(setup, "batch", &inputs)?;
        let (counts, _) = outputs.as_chunks::<4>();
        let counts: &[_; 3] = counts.try_into().map_err(|_| ends_too_soon())?;
        let [next_number, next_execution, next_review] = counts.map(u32::from_le_bytes);

        Ok(Self { next_number, next_execution, next_review })
    }

    /// The number of transactions that the batch holds.
    pub(super) fn size(&self) -> u32 {
        self.next_number.saturating_sub(1)
    }
}

/// The `execute` of each transaction that the `multisig.batch.part` read returns. The `execute` of an
/// unchecked transaction is empty.
pub(super) fn part_executes(setup: &Setup, part: &RangeInclusive<u32>) -> Result<Vec<Vec<u8>>, Failure> {
    let inputs = format!(
        r#"{{ "multisig": "{}", "transactionIndex": "{BATCH}", "first": {}, "last": {} }}"#,
        setup.multisig,
        part.start(),
        part.end()
    );
    let outputs = read_outputs(setup, "batch.part", &inputs)?;

    checked::borsh_vecs(&outputs).ok_or_else(ends_too_soon)
}

/// The `execute` of each checked transaction of `part`.
fn checked_executes(setup: &Setup, part: &RangeInclusive<u32>) -> Result<Vec<Vec<u8>>, Failure> {
    Ok(part_executes(setup, part)?.into_iter().filter(|execute| !execute.is_empty()).collect())
}

fn read_outputs(setup: &Setup, name: &str, inputs: &str) -> Result<Vec<u8>, Failure> {
    let (interface, implementation) = (format!("multisig.{name}"), format!("squads.v4.{name}"));
    let documents = intents_program_testing::Documents::compile(
        &[&read(&format!("interfaces/{interface}"))?],
        &[&read(&format!("implementations/{implementation}"))?],
        &crate::intents::intent_text(&interface, &implementation, inputs),
        &setup.proposer.pubkey(),
    )
    .map_err(failure)?;

    Ok(intents_program_testing::read(&setup.svm, &documents).map_err(failure)?.result.outputs)
}

fn ends_too_soon() -> Failure {
    failure("the read's outputs end too soon".to_owned())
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

    /// The approval of the transactions that the voter did not review yet.
    pub(super) fn approve(setup: &Setup) -> Result<Self, Failure> {
        let batch = BatchRead::of(setup)?;

        Self::approve_part(setup, batch.next_review..=batch.size())
    }

    /// The approval of `part`, which shows the `execute` of each of its checked transactions.
    pub(super) fn approve_part(setup: &Setup, part: RangeInclusive<u32>) -> Result<Self, Failure> {
        let inputs = format!(r#", "first": {}, "last": {}"#, part.start(), part.end());
        let executes = checked_executes(setup, &part)?;

        Ok(Self { inputs, executes, ..Self::plain("approveBatch") })
    }

    /// The execution of transaction `number`, which shows its `execute` when it stores one.
    pub(super) fn execute(setup: &Setup, number: u32) -> Result<Self, Failure> {
        let executes = checked_executes(setup, &(number..=number))?;

        Ok(Self { inputs: format!(r#", "transactionNumber": {number}"#), executes, ..Self::plain("executeBatch") })
    }

    pub(super) fn execute_next(setup: &Setup) -> Result<Self, Failure> {
        Self::execute(setup, BatchRead::of(setup)?.next_execution)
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
pub(super) struct TokenSend {
    mint: Address,
    pub(super) to: Address,
}

impl TokenSend {
    pub(super) fn funded(setup: &mut Setup) -> Result<Self, Failure> {
        let (mint, vault) = (Address::new_unique(), setup.vault);
        set_mint(&mut setup.svm, &mint, 6)?;
        set_token_account(&mut setup.svm, &associated_token_account(&vault, &mint), &mint, &vault, AMOUNT)?;

        Ok(Self { mint, to: Address::new_unique() })
    }

    pub(super) fn text(&self, setup: &Setup) -> String {
        let inputs = format!(
            r#"{{ "from": "{}", "to": "{}", "mint": "{}", "amount": "{AMOUNT}" }}"#,
            setup.vault, self.to, self.mint
        );

        stated_text("token.transfer", "splToken.transfer", &inputs)
    }

    pub(super) fn received(&self, setup: &Setup) -> Option<u64> {
        token_amount(&setup.svm, &associated_token_account(&self.to, &self.mint))
    }
}

/// The options of an addition whose vault pays for one new token account.
pub(super) fn token_options(setup: &Setup) -> ProposalOptions {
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
pub(super) fn open_token_batch(scoping: Scoping, count: u32) -> Result<(Member, Vec<TokenSend>), Failure> {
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
        let (multisig, voter) = (member.squads.multisig, member.squads.voter);
        let read = format!("\n\nexecute tx {number} of batch {BATCH} of {multisig} as {voter}, expiry ");
        assert!(text.contains(&read) && Setup::fits_a_ledger(&text), "{} bytes: {text}", text.len());

        for (other, stated) in (1..).zip(&sends) {
            assert_eq!(text.contains(&stated.to.to_string()), other == number, "{text}");
        }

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
fn a_vote_on_four_token_sends_is_refused_before_the_owner_signs() {
    let (mut member, _) = open_token_batch(Scoping::Open, 4).unwrap();

    let approve = Action::approve(&member.squads).unwrap();
    let plan = member.plan_batch(&approve).unwrap();
    let refused = member.text(&plan).unwrap_err();
    assert!(refused.error.contains("a hardware wallet signs at most 1212"), "{refused}");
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
