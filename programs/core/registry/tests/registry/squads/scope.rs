//! A Vector account's scope against real intents: a send, a paid send, a Squads vote and proposal,
//! and the intent of a stored `execute`. The registry checks every implementation version account that
//! it reads. A scoped account refuses a vote on a stored message that is not one `execute`.

use anchor_v2_testing::Signer;
use core::num::NonZeroU64;
use intents_engine::version_address;
use intents_planner::Plan;
use intents_spec::Implementation;
use intents_squads::{EXECUTE, INITIATE, VOTE};
use registry::RegistryError;

use super::release::{propose_release_paid_by, release_setup};
use super::*;
use crate::intents::read;
use crate::intents::spec_address;
use crate::svm::lamports;
use crate::vector::scope::entry;

const TRANSFER: &str = "interface:solana.org/token.transfer@^1";
const APPROVE: &str = "interface:solana.org/multisig.approve@^2";
const PROPOSE: &str = "interface:solana.org/multisig.propose@^1";
const EXECUTION: &str = "interface:solana.org/multisig.execute@^4";

/// The exact entry of a definition: `impl:<id>@<version>`.
fn exact(definition: &str) -> String {
    let field = |name: &str| {
        let (_, rest) = definition.split_once(&format!("\"{name}\": \"")).unwrap_or_default();
        rest.split_once('"').map(|(value, _)| value.to_owned()).unwrap_or_default()
    };

    format!("impl:{}@{}", field("id"), field("version"))
}

/// A member whose scope holds one entry for each of `rules`, and whose vault holds 5 SOL.
fn scoped(permissions: u8, rules: &[&str]) -> Result<Member, Failure> {
    let entries = rules.iter().map(|rule| entry(rule, vec![])).collect();

    Member::with_permissions(Scoping::Scope(entries), permissions)
}

/// The plan of a 1 SOL send from the vault to `to` by `transfer`.
fn send_plan_of(setup: &Setup, fee_payer: &Address, transfer: Transfer, to: &Address) -> Result<Plan, Failure> {
    let vault = setup.voter;
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/token.transfer@^1",
             "implementation": "solana.org/{}@^1",
             "inputs": {{ "from": "{vault}", "to": "{to}", "mint": "11111111111111111111111111111111", "amount": "{SOL}" }} }}"#,
        transfer.name()
    );
    let documents =
        compile(&setup.organization, definitions::TOKEN_TRANSFER, transfer.implementation(), &intent, fee_payer)?;

    prepare_for_voter(setup, &documents, &[])
}

/// The owner's signed send of 1 SOL to a new account, and that account's balance after.
fn send_one(member: &mut Member, transfer: Transfer) -> Result<u64, Failure> {
    let to = Address::new_unique();
    let fee_payer = member.payer().pubkey();
    let plan = send_plan_of(&member.squads, &fee_payer, transfer, &to)?;
    member.land(&plan)?;

    Ok(lamports(&member.squads.svm, &to))
}

#[test]
fn each_kind_of_entry_permits_the_send_and_another_entry_refuses_it() {
    let system_transfer = exact(definitions::SYSTEM_TRANSFER);
    let permitting = ["org:solana.org", TRANSFER, system_transfer.as_str()];
    let refusing = [
        "org:ore.com",
        "interface:solana.org/token.transfer@^2",
        "impl:solana.org/system.token.transfer@1.0.0",
        APPROVE,
    ];

    for rule in permitting {
        let mut member = scoped(VOTE, &[rule]).unwrap();
        assert_eq!(send_one(&mut member, Transfer::Static).unwrap(), SOL, "{rule}");
    }

    for rule in refusing {
        let mut member = scoped(VOTE, &[rule]).unwrap();
        let failed = send_one(&mut member, Transfer::Static).unwrap_err();
        assert!(failed.is(RegistryError::OutOfScope), "{rule}: {failed}");
    }
}

/// The ids come from the registry's version accounts. A copy of an in-scope version account at an
/// address that the registry does not own refuses, and an extra in-scope version account beside
/// the real one does not hide it. The planner refuses an out-of-scope send, so the scope admits the
/// send until the owner signs, and then admits only the builder's transfer.
#[test]
fn a_version_account_that_the_registry_does_not_own_never_passes() {
    let in_scope = exact(TEST_BUILDER_TRANSFER);
    let planned = exact(definitions::SYSTEM_TRANSFER);
    let mut member = scoped(VOTE, &[in_scope.as_str(), planned.as_str()]).unwrap();
    let builder = stated_transfer(&member.squads, Transfer::Builder, SOL).unwrap();
    let builder_id = *Implementation::parse(&builder.implementation).unwrap().id();
    let builder_version = version_address(DocumentKind::Implementation, &builder_id).unwrap();
    let real = spec_address(&member.wallet.setup().published.accounts.implementation_version);

    let to = Address::new_unique();
    let fee_payer = member.payer().pubkey();
    let plan = send_plan_of(&member.squads, &fee_payer, Transfer::Static, &to).unwrap();
    let instructions = member.signed(&plan).unwrap();
    member.narrow_scope(&[planned.as_str()]).unwrap();

    let forged = Address::new_unique();
    let mut account = member.squads.svm.get_account(&solana(&builder_version)).unwrap();
    account.owner = Address::new_unique();
    member.squads.svm.set_account(forged, account).unwrap();
    let mut spoofed = instructions.clone();
    spoofed.iter_mut().flat_map(|instruction| &mut instruction.accounts).for_each(|meta| {
        if meta.pubkey == solana(&real) {
            meta.pubkey = forged;
        }
    });
    let failed = member.send(&spoofed).unwrap_err();
    assert!(failed.is(anchor_lang::prelude::ProgramError::IllegalOwner), "{failed}");

    let mut extra = instructions;
    let verify = extra.get_mut(crate::vector::verify_position()).expect("the transaction holds a verify");
    verify
        .accounts
        .push(anchor_lang::solana_program::instruction::AccountMeta::new_readonly(solana(&builder_version), false));
    let failed = member.send(&extra).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
    assert_eq!(lamports(&member.squads.svm, &to), 0);
}

/// The paid send checks the scope as the plain send does.
#[test]
fn the_paid_send_checks_the_scope() {
    let fee = NonZeroU64::new(5_000).unwrap();
    let paid = |member: &mut Member| {
        let to = Address::new_unique();
        let fee_payer = member.payer().pubkey();
        member.pay_relay_fee(Some(fee));
        let plan = send_plan_of(&member.squads, &fee_payer, Transfer::Static, &to)?;
        member.land_paid(&plan)?;

        Ok::<_, Failure>(lamports(&member.squads.svm, &to))
    };

    let mut member = scoped(VOTE, &[APPROVE]).unwrap();
    let failed = paid(&mut member).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");

    let mut member = scoped(VOTE, &[TRANSFER]).unwrap();
    assert_eq!(paid(&mut member).unwrap(), SOL);
}

/// A scoped member proposes and approves a stored transfer, because both the vote and the stored
/// intent are in its scope.
#[test]
fn a_scoped_member_proposes_and_approves_an_in_scope_transfer() {
    let mut member = scoped(INITIATE | VOTE, &[PROPOSE, APPROVE, TRANSFER]).unwrap();

    member.propose(NEXT_INDEX).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}

/// A scope that holds every transfer until the test builder's transfer is stored. The scope then
/// holds only the static transfer, so the stored transfer is out of scope.
fn builder_proposed_then_narrowed(rules: &[&str]) -> Result<Member, Failure> {
    let mut member = scoped(INITIATE | VOTE, rules)?;
    let fee_payer = member.payer().pubkey();
    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), ..ProposalOptions::default() };
    let plan = propose_transfer(&member.squads, &fee_payer, Transfer::Builder, &options)?;
    member.land(&plan)?;
    member.narrow_scope(&[TRANSFER])?;
    member.widen_scope(vec![entry(&exact(definitions::SYSTEM_TRANSFER), vec![])])?;

    Ok(member)
}

/// The vote is in scope, but the transfer that the proposal stores is built by another
/// implementation. Proposing it refuses, and approving it after the scope narrowed refuses.
#[test]
fn a_scoped_member_refuses_an_out_of_scope_stored_intent() {
    let static_transfer = exact(definitions::SYSTEM_TRANSFER);
    let mut member = scoped(INITIATE | VOTE, &[PROPOSE, APPROVE, static_transfer.as_str()]).unwrap();
    let fee_payer = member.payer().pubkey();
    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), ..ProposalOptions::default() };
    let plan = propose_transfer(&member.squads, &fee_payer, Transfer::Builder, &options).unwrap();
    let failed = member.land(&plan).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), None);

    let mut member = builder_proposed_then_narrowed(&[PROPOSE, APPROVE, TRANSFER]).unwrap();
    let vote = vote_plan(&member.squads, Vote::Approve, NEXT_INDEX, &fee_payer).unwrap();
    let failed = member.land(&vote).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
}

/// The text check reads the scope for the stored intent of a vote, restrictions included. The vote
/// itself is in scope, and a deny of the stored transfer refuses it.
#[test]
fn a_scoped_member_refuses_a_vote_on_a_stored_intent_that_a_restriction_denies() {
    let mut member = scoped(INITIATE | VOTE, &[PROPOSE, APPROVE, TRANSFER]).unwrap();
    let fee_payer = member.payer().pubkey();
    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), ..ProposalOptions::default() };
    let plan = propose_transfer(&member.squads, &fee_payer, Transfer::Builder, &options).unwrap();
    member.land(&plan).unwrap();
    let deny = registry::ScopeEntryArgs { effect: 1, ..entry(TRANSFER, vec![]) };
    member.widen_scope(vec![deny]).unwrap();

    let vote = vote_plan(&member.squads, Vote::Approve, NEXT_INDEX, &fee_payer).unwrap();
    let failed = member.land(&vote).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
}

/// The execution runs outside `execute`, and its check reads the scope for the stored intent too.
#[test]
fn a_scoped_member_refuses_to_execute_an_out_of_scope_stored_intent() {
    let mut member = scoped(INITIATE | VOTE | EXECUTE, &[PROPOSE, APPROVE, EXECUTION, TRANSFER]).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    member.narrow_scope(&[TRANSFER]).unwrap();

    let failed = member.vote(Vote::Execute, NEXT_INDEX).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");

    member.widen_scope(vec![entry(TRANSFER, vec![])]).unwrap();
    member.vote(Vote::Execute, NEXT_INDEX).unwrap();
    assert_eq!(member.transferred(), SOL);
}

/// The setup's first transaction holds a raw instruction and no `execute`. A Vector check
/// refuses it for an open scope and for a scoped one, because nothing checks the instruction when
/// it runs.
#[test]
fn a_vector_member_refuses_a_raw_proposal_in_every_scope() {
    let mut restricted = scoped(VOTE, &[APPROVE, TRANSFER]).unwrap();
    let mut open = Member::with_permissions(Scoping::Open, VOTE).unwrap();

    for member in [&mut restricted, &mut open] {
        let plan = member.vote_plan(Vote::Approve, TRANSACTION_INDEX).unwrap();
        assert!(member.text(&plan).unwrap().contains(NOT_CHECKED));

        let failed = member.land(&plan).unwrap_err();
        assert!(failed.is(RegistryError::UncheckedOutput), "{failed}");
        assert_eq!(proposal_status(&member.squads, TRANSACTION_INDEX), Some(ACTIVE));
    }
}

/// A paused stated intent stops the proposal that states it, which the registry checks as a nested
/// intent. The unpaused transfer runs again.
#[test]
fn a_paused_stated_intent_stops_the_proposal() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE | VOTE).unwrap();
    let fee_payer = member.payer().pubkey();
    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), ..ProposalOptions::default() };
    let plan = propose_transfer(&member.squads, &fee_payer, Transfer::Builder, &options).unwrap();

    let pauser = crate::svm::pause_authority();
    let setup = &mut member.squads;
    let index = setup.organization.index(DocumentKind::Implementation, Transfer::Builder.name());
    let pause = crate::client::set_definition_paused(&pauser.pubkey(), &index, true);
    crate::svm::send(&mut setup.svm, &[pause], &[&pauser]).unwrap();

    let failed = member.land(&plan).unwrap_err();
    assert!(failed.is(RegistryError::DefinitionPaused), "{failed}");
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), None);

    let pause_admin = crate::svm::pause_admin();
    let unpause = crate::client::set_definition_paused(&pause_admin.pubkey(), &index, false);
    crate::svm::send(&mut member.squads.svm, &[unpause], &[&pause_admin]).unwrap();
    member.land(&plan).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
}

const REJECT: &str = "interface:solana.org/multisig.reject@^1";

/// The rejection by `setup.voter` of the transaction at `index`. It names no stored `execute`.
fn reject_plan(setup: &Setup, index: u64, fee_payer: &Address) -> Result<Plan, Failure> {
    closing_vote_plan(setup, "reject", index, fee_payer)
}

/// The vote `verb` by `setup.voter` on the transaction at `index`, which reads no stored intent.
fn closing_vote_plan(setup: &Setup, verb: &str, index: u64, fee_payer: &Address) -> Result<Plan, Failure> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/multisig.{verb}@^1",
             "implementation": "solana.org/squads.v4.{verb}@^1",
             "inputs": {{ "member": "{}", "multisig": "{}", "transactionIndex": "{index}" }} }}"#,
        setup.voter, setup.multisig,
    );
    let interface = read(&format!("interfaces/multisig.{verb}"))?;
    let implementation = read(&format!("implementations/squads.v4.{verb}"))?;
    let documents = compile(&setup.organization, &interface, &implementation, &intent, fee_payer)?;

    prepare_for_voter(setup, &documents, &[])
}

/// Whether the proposal at `index` lists the voter among its rejections or approvals.
fn proposal_names_voter(setup: &Setup, index: u64) -> bool {
    let multisig = spec_address(&setup.multisig);
    let Ok(proposal) = squads::proposal_address(&multisig, index) else { return false };
    let data = setup.svm.get_account(&solana(&proposal)).map(|account| account.data).unwrap_or_default();

    data.windows(32).any(|window| window == setup.voter.as_ref())
}

/// A rejection authorizes nothing that the proposal holds, so its check reads no stored intent. A
/// vault whose scope holds the rejection rejects a proposal whose stored transfer is out of its
/// scope, and the same vault cannot approve that proposal.
#[test]
fn a_scoped_member_rejects_an_out_of_scope_proposal_that_it_cannot_approve() {
    let mut member = builder_proposed_then_narrowed(&[PROPOSE, APPROVE, REJECT, TRANSFER]).unwrap();
    let fee_payer = member.payer().pubkey();

    let vote = vote_plan(&member.squads, Vote::Approve, NEXT_INDEX, &fee_payer).unwrap();
    let failed = member.land(&vote).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
    assert!(!proposal_names_voter(&member.squads, NEXT_INDEX));

    let reject = reject_plan(&member.squads, NEXT_INDEX, &fee_payer).unwrap();
    let setup = &member.squads;
    let rejects = format!("\nreject tx {NEXT_INDEX} of {} as {}", setup.multisig, setup.voter);
    assert!(member.text(&reject).unwrap().contains(&rejects));
    member.land(&reject).unwrap();
    assert!(proposal_names_voter(&member.squads, NEXT_INDEX));
}

/// A rejection names its proposal by the multisig and the index, and a stale or closed proposal
/// refuses as an approval does. The raw first transaction, which a scoped vault cannot approve,
/// takes a rejection too.
#[test]
fn a_rejection_names_its_proposal_and_refuses_a_closed_one() {
    let mut member = scoped(VOTE, &[REJECT]).unwrap();
    let fee_payer = member.payer().pubkey();

    let reject = reject_plan(&member.squads, TRANSACTION_INDEX, &fee_payer).unwrap();
    member.land(&reject).unwrap();
    assert!(proposal_names_voter(&member.squads, TRANSACTION_INDEX));

    approve_as_proposer(&mut member.squads).unwrap();
    assert_eq!(proposal_status(&member.squads, TRANSACTION_INDEX), Some(APPROVED));
    assert!(reject_plan(&member.squads, TRANSACTION_INDEX, &fee_payer).is_err());
}

const CANCEL: &str = "interface:solana.org/multisig.cancel@^1";
const CANCELLED: u8 = 6;

/// A vault cancels a proposal once it is approved, and the planner refuses a cancellation of an
/// active proposal. The threshold of 1 makes one cancellation enough.
#[test]
fn a_scoped_member_cancels_an_approved_proposal() {
    let mut member = scoped(VOTE, &[CANCEL]).unwrap();
    let fee_payer = member.payer().pubkey();
    assert!(closing_vote_plan(&member.squads, "cancel", TRANSACTION_INDEX, &fee_payer).is_err());

    approve_as_proposer(&mut member.squads).unwrap();
    let cancel = closing_vote_plan(&member.squads, "cancel", TRANSACTION_INDEX, &fee_payer).unwrap();
    let setup = &member.squads;
    let cancels = format!("\ncancel tx {TRANSACTION_INDEX} of {} as {}", setup.multisig, setup.voter);
    assert!(member.text(&cancel).unwrap().contains(&cancels));
    member.land(&cancel).unwrap();

    assert_eq!(proposal_status(&member.squads, TRANSACTION_INDEX), Some(CANCELLED));
    assert!(proposal_names_voter(&member.squads, TRANSACTION_INDEX));
}

const RELEASE: &str = "interface:solana.org/program.release@^2";

/// A release is in scope only when the scope names `program.release`. A scope without it refuses
/// the proposal and the vote.
#[test]
fn a_release_out_of_scope_is_refused() {
    let mut member = scoped(INITIATE | VOTE | EXECUTE, &[PROPOSE, APPROVE]).unwrap();
    let fee_payer = member.payer().pubkey();
    let intents = release_setup(&mut member.squads).unwrap();

    let plan = propose_release_paid_by(&member.squads, &intents, &fee_payer).unwrap();
    let failed = member.land(&plan).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");

    member.widen_scope(vec![entry(RELEASE, vec![])]).unwrap();
    member.land(&plan).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));

    member.narrow_scope(&[RELEASE]).unwrap();
    let vote = vote_plan(&member.squads, Vote::Approve, NEXT_INDEX, &fee_payer).unwrap();
    let failed = member.land(&vote).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
}
