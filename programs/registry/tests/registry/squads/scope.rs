//! A bunker's scope against real intents: a send, a paid send, a Squads vote and proposal, and a
//! stated or witnessed flow. The bunker checks every implementation version account that the
//! registry reads, and a scoped bunker refuses a witness that nothing checks when it runs.

use anchor_v2_testing::{Keypair, Signer};
use registry::RegistryError;
use sdp_intents_bunker_text::{ScopeMode, StoredScope, NARROW_SCOPE_RULE, WIDEN_SCOPE_RULE};
use sdp_intents_check_call::bunker::RelayFee;
use sdp_intents_planner::Plan;
use sdp_intents_squads::{EXECUTE, INITIATE, VOTE};

use super::admin::{run_admin, AdminIntent};
use super::relay_outflow::organization_transfer;
use super::release::{propose_release, release_setup, vote_on_release};
use super::*;
use crate::intents::read;
use crate::intents::spec_address;
use crate::svm::lamports;

const TRANSFER: &str = "interface:chewing.glass/token.transfer@^1";
const APPROVE: &str = "interface:chewing.glass/multisig.approve@^2";
const PROPOSE: &str = "interface:chewing.glass/multisig.propose@^1";

#[test]
fn a_new_bunker_runs_prototype_intents_and_requires_a_widening_for_another_organization() {
    let owner = Keypair::new();
    let (mut setup, relayer) = new_bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    setup.svm.airdrop(&vault, 2 * SOL).unwrap();

    assert_eq!(send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap(), SOL);

    let plan = organization_transfer(&mut setup, &relayer, "ore.com").unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let denied = send_signed(&mut setup, &owner, &relayer, &call, &call.text).unwrap_err();
    assert!(denied.is(bunker::BunkerError::OutOfScope), "{denied}");

    let widening = AdminIntent::widen(&vault, &["org:ore.com"], ScopeMode::Scoped);
    run_admin(&mut setup, &owner, &relayer, &widening).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text).unwrap();
}

/// The exact entry of a definition: `impl:<id>@<version>`.
fn exact(definition: &str) -> String {
    let field = |name: &str| {
        let (_, rest) = definition.split_once(&format!("\"{name}\": \"")).unwrap_or_default();
        rest.split_once('"').map(|(value, _)| value.to_owned()).unwrap_or_default()
    };

    format!("impl:{}@{}", field("id"), field("version"))
}

/// The owner changes the bunker's scope by the admin intents, through the relayer: a widening for
/// the additions and an open mode, then a narrowing for the removals and a scoped mode. A change
/// that scopes the bunker also adds the rules of both admin intents, so a later change stays
/// possible.
pub(super) fn set_scope(
    setup: &mut Setup,
    owner: &Keypair,
    relayer: &Keypair,
    add: &[&str],
    remove: &[&str],
    mode: ScopeMode,
) -> Result<(), Failure> {
    let vault = setup.voter;
    let bunker = bunker_addresses(&spec_address(&owner.pubkey()))?.bunker();
    let data = setup.svm.get_account(&solana(&bunker)).ok_or_else(|| failure("no bunker".to_owned()))?.data;
    let stored = StoredScope::parse(&data).ok_or_else(|| failure("no scope".to_owned()))?;
    let current = stored.mode;
    let held: Vec<String> = stored.entries.iter().filter_map(|entry| entry.name().map(str::to_owned)).collect();
    let editable = [WIDEN_SCOPE_RULE, NARROW_SCOPE_RULE]
        .into_iter()
        .filter(|rule| mode == ScopeMode::Scoped && !held.iter().any(|name| name == rule) && !add.contains(rule));
    let added: Vec<&str> = add.iter().copied().chain(editable).collect();
    let widened = match (current, mode) {
        (_, ScopeMode::Open) | (ScopeMode::Open, ScopeMode::Scoped) => ScopeMode::Open,
        (ScopeMode::Scoped, ScopeMode::Scoped) => ScopeMode::Scoped,
    };

    if !added.is_empty() || widened != current {
        run_admin(setup, owner, relayer, &AdminIntent::widen(&vault, &added, widened))?;
    }

    if !remove.is_empty() || widened != mode {
        run_admin(setup, owner, relayer, &AdminIntent::narrow(&vault, remove, mode))?;
    }

    Ok(())
}

/// A bunker whose vault holds 3 SOL, with `permissions` in the multisig.
fn scoped_bunker(permissions: u8) -> Result<(Setup, Keypair, Keypair), Failure> {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, permissions)?;
    let vault = setup.voter;
    setup.svm.airdrop(&vault, 2 * SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    Ok((setup, owner, relayer))
}

/// The plan of a 1 SOL send from the vault to `to` by `implementation`.
pub(super) fn send_plan_of(
    setup: &Setup,
    relayer: &Keypair,
    transfer: Transfer,
    to: &Address,
) -> Result<Plan, Failure> {
    let vault = setup.voter;
    let intent = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
             "implementation": "chewing.glass/{}@^1",
             "inputs": {{ "from": "{vault}", "to": "{to}", "mint": "11111111111111111111111111111111", "amount": "{SOL}" }} }}"#,
        transfer.name()
    );
    let documents = compile(
        &setup.organization,
        definitions::TOKEN_TRANSFER,
        transfer.implementation(),
        &intent,
        &relayer.pubkey(),
    )?;

    prepare_for_voter(setup, &documents, &[], &[])
}

/// The owner's signed send of 1 SOL to a new account, and that account's balance after.
pub(super) fn send_one(
    setup: &mut Setup,
    owner: &Keypair,
    relayer: &Keypair,
    transfer: Transfer,
) -> Result<u64, Failure> {
    let to = Address::new_unique();
    let plan = send_plan_of(setup, relayer, transfer, &to)?;
    let call = bunker_call(setup, &plan, owner)?;
    send_signed(setup, owner, relayer, &call, &call.text.clone())?;

    Ok(lamports(&setup.svm, &to))
}

#[test]
fn each_kind_of_entry_permits_the_send_and_another_entry_refuses_it() {
    let system_transfer = exact(definitions::SYSTEM_TRANSFER);
    let permitting = ["org:chewing.glass", TRANSFER, system_transfer.as_str()];
    let refusing = [
        "org:ore.com",
        "interface:chewing.glass/token.transfer@^2",
        "impl:chewing.glass/system.token.transfer@1.0.0",
        APPROVE,
    ];

    for entry in permitting {
        let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
        set_scope(&mut setup, &owner, &relayer, &[entry], &[], ScopeMode::Scoped).unwrap();
        assert_eq!(send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap(), SOL, "{entry}");
    }

    for entry in refusing {
        let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
        set_scope(&mut setup, &owner, &relayer, &[entry], &[], ScopeMode::Scoped).unwrap();
        let failed = send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap_err();
        assert!(failed.is(bunker::BunkerError::OutOfScope), "{entry}: {failed}");
    }
}

/// An open scope runs every intent whatever its entries hold. A scope with no entries runs none.
#[test]
fn open_runs_everything_and_an_empty_scope_runs_nothing() {
    let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
    set_scope(&mut setup, &owner, &relayer, &["org:ore.com"], &[], ScopeMode::Open).unwrap();
    assert_eq!(send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap(), SOL);

    set_scope(&mut setup, &owner, &relayer, &[], &["org:ore.com"], ScopeMode::Scoped).unwrap();
    let failed = send_one(&mut setup, &owner, &relayer, Transfer::Static).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");
}

/// The ids come from the registry's version accounts. A copy of an in-scope version account at an
/// address that the registry does not own refuses, and an extra in-scope version account beside
/// the real one does not hide it.
#[test]
fn a_version_account_that_the_registry_does_not_own_never_passes() {
    let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
    let in_scope = exact(TEST_BUILDER_TRANSFER);
    set_scope(&mut setup, &owner, &relayer, &[in_scope.as_str()], &[], ScopeMode::Scoped).unwrap();

    let to = Address::new_unique();
    let builder = send_plan_of(&setup, &relayer, Transfer::Builder, &to).unwrap();
    let builder_call = bunker_call(&mut setup, &builder, &owner).unwrap();
    let builder_version = version_account(&builder_call).unwrap();
    let plan = send_plan_of(&setup, &relayer, Transfer::Static, &to).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let real = version_account(&call).unwrap();

    let forged = Address::new_unique();
    let mut account = setup.svm.get_account(&solana(&builder_version)).unwrap();
    account.owner = Address::new_unique();
    setup.svm.set_account(forged, account).unwrap();
    let mut spoofed = call.clone();
    replace_account(&mut spoofed, &real, &spec_address(&forged));
    let failed = send_signed(&mut setup, &owner, &relayer, &spoofed, &call.text).unwrap_err();
    assert!(failed.is(bunker::BunkerError::WrongAccount), "{failed}");

    let mut extra = call.clone();
    let execute = extra.instructions.last_mut().unwrap();
    execute.accounts.push(sdp_intents_planner::AccountMeta {
        address: builder_version,
        role: sdp_intents_spec::AccountRole::Readonly,
    });
    let failed = send_signed(&mut setup, &owner, &relayer, &extra, &call.text).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");
    assert_eq!(lamports(&setup.svm, &to), 0);
}

/// The implementation version account of the execute, at the check's sixth account.
fn version_account(call: &BunkerCall) -> Result<sdp_intents_spec::Address, Failure> {
    let execute = call.instructions.last().ok_or_else(|| failure("no execute".to_owned()))?;
    execute
        .accounts
        .get(bunker_call::execute_accounts::UNPAID_CHECK + 4)
        .map(|meta| meta.address)
        .ok_or_else(|| failure("no version".to_owned()))
}

fn replace_account(call: &mut BunkerCall, from: &sdp_intents_spec::Address, to: &sdp_intents_spec::Address) {
    call.instructions.iter_mut().flat_map(|instruction| &mut instruction.accounts).for_each(|meta| {
        if meta.address == *from {
            meta.address = *to;
        }
    });
}

/// The paid execute checks the scope as the plain execute does.
#[test]
fn the_paid_execute_checks_the_scope() {
    let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
    let fee = RelayFee {
        mint: sdp_intents_spec::Address([0; 32]),
        amount: core::num::NonZeroU64::new(5_000).unwrap(),
        recipient: spec_address(&relayer.pubkey()),
    };
    let paid = |setup: &mut Setup, owner: &Keypair, relayer: &Keypair| {
        let to = Address::new_unique();
        let plan = send_plan_of(setup, relayer, Transfer::Static, &to)?;
        let owner_address = spec_address(&owner.pubkey());
        let addresses = bunker_addresses(&owner_address)?;
        let bunker = addresses.bunker();
        let state = BunkerState {
            owner: &owner_address,
            addresses,
            owner_kind: bunker_call::OwnerKind::Ed25519,
            nonces: setup.svm.get_account(&solana(&bunker)).and_then(|account| bunker_call::nonces(&account.data)),
            lane: bunker_call::Lane::L0,
            cluster: "mainnet",
            issued_at: u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp)
                .map_err(|error| failure(error.to_string()))?,
            maximum: bunker_call::MessageAge::DEFAULT,
        };
        let call = BunkerCall::from_plan_with_fee(&plan, &state, Some(&fee), None).map_err(failure)?;
        send_signed(setup, owner, relayer, &call, &call.text.clone())?;

        Ok::<_, Failure>(lamports(&setup.svm, &to))
    };

    set_scope(&mut setup, &owner, &relayer, &[APPROVE], &[], ScopeMode::Scoped).unwrap();
    let failed = paid(&mut setup, &owner, &relayer).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");

    set_scope(&mut setup, &owner, &relayer, &[TRANSFER], &[], ScopeMode::Scoped).unwrap();
    assert_eq!(paid(&mut setup, &owner, &relayer).unwrap(), SOL);
}

/// A scoped member proposes and approves a stored transfer, because both the vote and the stored
/// intent are in its scope.
#[test]
fn a_scoped_member_proposes_and_approves_an_in_scope_transfer() {
    let (mut setup, owner, relayer) = scoped_bunker(INITIATE | VOTE).unwrap();
    set_scope(&mut setup, &owner, &relayer, &[PROPOSE, APPROVE, TRANSFER], &[], ScopeMode::Scoped).unwrap();

    let plan = propose_plan(&setup, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));

    let plan = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(APPROVED));
}

/// The vote is in scope, but the transfer that the proposal stores is built by another
/// implementation. Proposing it refuses, and approving it after an open bunker proposed it refuses.
#[test]
fn a_scoped_member_refuses_an_out_of_scope_stored_intent() {
    let static_transfer = exact(definitions::SYSTEM_TRANSFER);
    let scope = [PROPOSE, APPROVE, static_transfer.as_str()];

    let (mut setup, owner, relayer) = scoped_bunker(INITIATE | VOTE).unwrap();
    set_scope(&mut setup, &owner, &relayer, &scope, &[], ScopeMode::Scoped).unwrap();
    let plan = propose_plan_of(&setup, &relayer.pubkey(), Transfer::Builder).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), None);

    let (mut setup, owner, relayer) = scoped_bunker(INITIATE | VOTE).unwrap();
    let plan = propose_plan_of(&setup, &relayer.pubkey(), Transfer::Builder).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    set_scope(&mut setup, &owner, &relayer, &scope, &[], ScopeMode::Scoped).unwrap();

    let vote = vote_plan_of(&setup, Vote::Approve, NEXT_INDEX, &relayer.pubkey(), Transfer::Builder).unwrap();
    let call = bunker_call(&mut setup, &vote, &owner).unwrap();
    let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}

/// The setup's first transaction holds raw instructions with no stored check. An open bunker
/// approves it with a transfer as its witness. A scoped bunker refuses it, because nothing holds
/// the instructions to that transfer when they run.
#[test]
fn a_scoped_member_refuses_a_raw_proposal() {
    let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
    set_scope(&mut setup, &owner, &relayer, &[APPROVE, TRANSFER], &[], ScopeMode::Scoped).unwrap();

    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    assert!(call.text.contains(NOT_CHECKED), "{}", call.text);
    let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
    assert!(failed.is(RegistryError::UncheckedOutput), "{failed}");
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(ACTIVE));

    let (mut open, owner, relayer) = scoped_bunker(VOTE).unwrap();
    let plan = vote_plan(&open, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut open, &plan, &owner).unwrap();
    send_signed(&mut open, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(proposal_status(&open, TRANSACTION_INDEX), Some(APPROVED));
}

/// A paused stated intent stops the proposal that states it, which the bunker's
/// `begin_inner_intent` checks as a nested intent. The unpaused transfer runs again.
#[test]
fn a_paused_stated_intent_stops_the_proposal() {
    let (mut setup, owner, relayer) = scoped_bunker(INITIATE | VOTE).unwrap();
    let plan = propose_plan_of(&setup, &relayer.pubkey(), Transfer::Builder).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();

    let pauser = crate::svm::pause_authority();
    let index =
        setup.organization.index(sdp_intents_spec::wire::DocumentKind::Implementation, Transfer::Builder.name());
    let pause = crate::client::set_definition_paused(&pauser.pubkey(), &index, true);
    crate::svm::send(&mut setup.svm, &[pause], &[&pauser]).unwrap();

    let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
    assert!(failed.is(RegistryError::DefinitionPaused), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), None);

    let unpause = crate::client::set_definition_paused(&pauser.pubkey(), &index, false);
    crate::svm::send(&mut setup.svm, &[unpause], &[&pauser]).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}

/// A `wrapper:` rule for the proposal permits it to state a transfer that the scope does not list,
/// because the wrapper checks its stated intent. The same transfer without the proposal refuses. An
/// `impl:` rule for the proposal still checks the stated transfer.
#[test]
fn a_wrapper_rule_skips_only_the_stated_intent() {
    let propose = exact(definitions::SQUADS_V4_PROPOSE);
    let wrapper = propose.replacen("impl:", "wrapper:", 1);

    let (mut setup, owner, relayer) = scoped_bunker(INITIATE | VOTE).unwrap();
    let vault = setup.voter;
    let widening = AdminIntent::widen(&vault, &[wrapper.as_str()], ScopeMode::Open);
    let text = run_admin(&mut setup, &owner, &relayer, &widening).unwrap();
    assert!(text.contains(&format!(r#"add "{wrapper}" to scope"#)), "{text}");
    set_scope(&mut setup, &owner, &relayer, &[], &[], ScopeMode::Scoped).unwrap();

    let plan = propose_plan_of(&setup, &relayer.pubkey(), Transfer::Builder).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
    let unwrapped = send_one(&mut setup, &owner, &relayer, Transfer::Builder).unwrap_err();
    assert!(unwrapped.is(bunker::BunkerError::OutOfScope), "{unwrapped}");

    let (mut setup, owner, relayer) = scoped_bunker(INITIATE | VOTE).unwrap();
    set_scope(&mut setup, &owner, &relayer, &[propose.as_str()], &[], ScopeMode::Scoped).unwrap();
    let plan = propose_plan_of(&setup, &relayer.pubkey(), Transfer::Builder).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), None);
}

const REJECT: &str = "interface:chewing.glass/multisig.reject@^1";

/// The rejection by `setup.voter` of the transaction at `index`. It has no witness.
fn reject_plan(setup: &Setup, index: u64, fee_payer: &Address) -> Result<Plan, Failure> {
    unwitnessed_vote_plan(setup, "reject", index, fee_payer)
}

/// The vote `verb` by `setup.voter` on the transaction at `index`, which reads no stored intent.
fn unwitnessed_vote_plan(setup: &Setup, verb: &str, index: u64, fee_payer: &Address) -> Result<Plan, Failure> {
    let intent = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "chewing.glass/multisig.{verb}@^1",
             "implementation": "chewing.glass/squads.v4.{verb}@^1",
             "inputs": {{ "member": "{}", "multisig": "{}", "transactionIndex": "{index}" }} }}"#,
        setup.voter, setup.multisig,
    );
    let interface = read(&format!("interfaces/multisig.{verb}"))?;
    let implementation = read(&format!("implementations/squads.v4.{verb}"))?;
    let documents = compile(&setup.organization, &interface, &implementation, &intent, fee_payer)?;

    prepare_for_voter(setup, &documents, &[], &[])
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
    let static_transfer = exact(definitions::SYSTEM_TRANSFER);
    let (mut setup, owner, relayer) = scoped_bunker(INITIATE | VOTE).unwrap();
    let plan = propose_plan_of(&setup, &relayer.pubkey(), Transfer::Builder).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    let scope = [APPROVE, REJECT, static_transfer.as_str()];
    set_scope(&mut setup, &owner, &relayer, &scope, &[], ScopeMode::Scoped).unwrap();

    let vote = vote_plan_of(&setup, Vote::Approve, NEXT_INDEX, &relayer.pubkey(), Transfer::Builder).unwrap();
    let call = bunker_call(&mut setup, &vote, &owner).unwrap();
    let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");
    assert!(!proposal_names_voter(&setup, NEXT_INDEX));

    let reject = reject_plan(&setup, NEXT_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &reject, &owner).unwrap();
    let rejects = format!("\nreject tx {NEXT_INDEX} of {} as {}", setup.multisig, setup.voter);
    assert!(call.text.contains(&rejects), "{}", call.text);
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert!(proposal_names_voter(&setup, NEXT_INDEX));
}

/// A rejection names its proposal by the multisig and the index, and a stale or closed proposal
/// refuses as an approval does. The raw first transaction, which a scoped vault cannot approve,
/// takes a rejection too.
#[test]
fn a_rejection_names_its_proposal_and_refuses_a_closed_one() {
    let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
    set_scope(&mut setup, &owner, &relayer, &[REJECT], &[], ScopeMode::Scoped).unwrap();

    let reject = reject_plan(&setup, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &reject, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert!(proposal_names_voter(&setup, TRANSACTION_INDEX));

    approve_as_proposer(&mut setup).unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
    assert!(reject_plan(&setup, TRANSACTION_INDEX, &relayer.pubkey()).is_err());
}

const CANCEL: &str = "interface:chewing.glass/multisig.cancel@^1";
const CANCELLED: u8 = 6;

/// A vault cancels a proposal once it is approved, and the planner refuses a cancellation of an
/// active proposal. The threshold of 1 makes one cancellation enough.
#[test]
fn a_scoped_member_cancels_an_approved_proposal() {
    let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
    set_scope(&mut setup, &owner, &relayer, &[CANCEL], &[], ScopeMode::Scoped).unwrap();
    assert!(unwitnessed_vote_plan(&setup, "cancel", TRANSACTION_INDEX, &relayer.pubkey()).is_err());

    approve_as_proposer(&mut setup).unwrap();
    let cancel = unwitnessed_vote_plan(&setup, "cancel", TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &cancel, &owner).unwrap();
    let cancels = format!("\ncancel tx {TRANSACTION_INDEX} of {} as {}", setup.multisig, setup.voter);
    assert!(call.text.contains(&cancels), "{}", call.text);
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();

    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(CANCELLED));
    assert!(proposal_names_voter(&setup, TRANSACTION_INDEX));
}

const RELEASE: &str = "interface:chewing.glass/program.release@^2";
const UPGRADE: &str = "interface:chewing.glass/program.upgrade@^2";
const SET_IDL: &str = "interface:chewing.glass/program.setIdl@^1";

/// A stated flow and a witnessed flow are in scope only when the flow and each step are. A scope
/// without the IDL step refuses the proposal and the vote.
#[test]
fn a_flow_with_one_out_of_scope_step_is_refused() {
    let (mut setup, owner, relayer) = scoped_bunker(INITIATE | VOTE | EXECUTE).unwrap();
    let intents = release_setup(&mut setup).unwrap();
    set_scope(&mut setup, &owner, &relayer, &[PROPOSE, APPROVE, RELEASE, UPGRADE], &[], ScopeMode::Scoped).unwrap();

    let plan = propose_release(&setup, &intents, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");

    set_scope(&mut setup, &owner, &relayer, &[SET_IDL], &[], ScopeMode::Scoped).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));

    set_scope(&mut setup, &owner, &relayer, &[], &[SET_IDL], ScopeMode::Scoped).unwrap();
    let vote = vote_on_release(&setup, &intents, Vote::Approve, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &vote, &owner).unwrap();
    let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
    assert!(failed.is(bunker::BunkerError::OutOfScope), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}

/// The compute and the size of a bunker send under an open scope, 10 entries, and 500 entries.
/// Run with `cargo test -p registry --test registry measure_scoped -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_scoped_bunker_send() {
    for size in [0usize, 10, 500] {
        let (mut setup, owner, relayer) = scoped_bunker(VOTE).unwrap();
        let names: Vec<String> = (0..size.saturating_sub(1))
            .map(|index| format!("impl:chewing.glass/scope.filler{index}@1.0.0"))
            .chain((size > 0).then(|| TRANSFER.to_owned()))
            .collect();
        for chunk in names.chunks(10) {
            let add: Vec<&str> = chunk.iter().map(String::as_str).collect();
            set_scope(&mut setup, &owner, &relayer, &add, &[], ScopeMode::Scoped).unwrap();
        }

        let to = Address::new_unique();
        let plan = send_plan_of(&setup, &relayer, Transfer::Static, &to).unwrap();
        let call = bunker_call(&mut setup, &plan, &owner).unwrap();
        let signature: [u8; 64] = owner.sign_message(call.text.as_bytes()).into();
        let transaction = bunker_call::signed_transaction(
            &call,
            &bunker_call::TextSignature::ed25519_text(&signature),
            &spec_address(&relayer.pubkey()),
        )
        .unwrap();
        let bytes = sdp_intents_program_testing::v1_size(&transaction).unwrap();
        let sent = sdp_intents_program_testing::send_instructions(
            &mut setup.svm,
            &spec_address(&relayer.pubkey()),
            &transaction.instructions,
            &[&relayer],
        )
        .unwrap();
        assert_eq!(lamports(&setup.svm, &to), SOL);
        report_scoped(size, sent.compute_units_consumed, bytes);
    }
}

#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn report_scoped(entries: usize, units: u64, bytes: usize) {
    let mode = if entries == 0 { "open".to_owned() } else { format!("{entries} entries") };
    println!("MEASURE bunker send, scope {mode}: {units} CU, {bytes} bytes");
}
