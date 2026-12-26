//! Attacks on a stored `execute`, one test each. Each one is refused, so a change that lets one
//! through fails here.
//!
//! | Attack | Refused by |
//! | :-- | :-- |
//! | The message holds more than one `execute`, or an `execute` of another form | a vote's text says that nothing checks it, and a Vector vote fails |
//! | The `execute` holds other arguments than a vote's text | the planner, and the registry in the vote |
//! | The stored accounts differ from the arguments | `execute` when it runs |
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic, reason = "the helpers panic like their tests")]

use anchor_v2_testing::{Keypair, Signer};
use intents_engine::{index_address, version_address};
use intents_message::MessageKey;
use intents_spec::builder::AccountMetaV1;
use intents_spec::invocation::execute_args::{AccountSlot, ChainedInputV1, ExecuteArgsView, StepView};
use intents_spec::invocation::nested_call::{NestedCallView, NESTED_DOCUMENT_ACCOUNTS};
use intents_spec::{AccountRole, Address as SpecAddress, Implementation, Index, EXECUTE as EXECUTE_DISCRIMINATOR};
use intents_squads::ALL_PERMISSIONS;
use registry::RegistryError;

use super::checked::{
    execute_directly, failed_in, proposed, store, store_and_approve, stored_data, stored_execute, stored_read, Compact,
    CompactInstruction,
};
use super::*;
use crate::svm::send_plan;

fn execute_args(data: &[u8]) -> ExecuteArgsView<'_> {
    ExecuteArgsView::parse(data.strip_prefix(&EXECUTE_DISCRIMINATOR).unwrap()).unwrap()
}

/// The instruction data of the plan's `execute`.
fn execute_of(plan: &Plan) -> &[u8] {
    &plan.transaction.instructions[plan.intents[0].verify.unwrap()].data
}

/// A System transfer of `lamports` from the vault to the recipient, whose keys `message` holds.
fn raw_transfer(setup: &Setup, message: &Compact, lamports: u64) -> CompactInstruction {
    let position = |address: &Address| {
        let address = spec_address(address);

        u8::try_from(message.keys().iter().position(|key| key.address == address).unwrap()).unwrap()
    };

    CompactInstruction {
        program: position(&Address::default()),
        accounts: vec![position(&setup.vault), position(&setup.to)],
        data: [&2u32.to_le_bytes()[..], &lamports.to_le_bytes()].concat(),
    }
}

/// Each message that differs from the honest proposal's in its form.
pub(super) fn messages_of_another_form(setup: &Setup, honest: &Compact) -> Vec<(&'static str, Compact)> {
    let data = honest.execute_data().unwrap();
    let args = execute_args(data);
    let [step] = args.steps[..] else { panic!("not one step") };
    let nested_calls = NestedCallView { data, accounts: &[] }.bytes().unwrap();
    let to = u8::try_from(honest.keys().iter().position(|key| key.address == spec_address(&setup.to)).unwrap());
    let to = to.unwrap();

    let with_calls = |instructions: Vec<CompactInstruction>| Compact { instructions, ..honest.clone() };
    let with_args = |args: ExecuteArgsView<'_>| honest.with_data(args.instruction_data().unwrap());
    let with_payer = |payer: usize| {
        let mut message = honest.clone();
        message.instructions[0].accounts[payer] = to;

        message
    };
    let another_program = {
        let mut message = honest.clone();
        let program = u8::try_from(message.keys.len()).unwrap();
        message.keys.push(MessageKey { address: spec_address(&squads_builder::ID), role: AccountRole::Readonly });
        message.instructions[0].program = program;

        message
    };
    let execute = honest.instructions[0].clone();
    let chained = [ChainedInputV1 { input: Index::new(0), step: Index::new(0), output: Index::new(0) }];

    vec![
        ("a transfer after", with_calls(vec![execute.clone(), raw_transfer(setup, honest, SOL)])),
        ("a transfer before", with_calls(vec![raw_transfer(setup, honest, SOL), execute.clone()])),
        ("two executes", with_calls(vec![execute.clone(), execute])),
        ("another program", another_program),
        ("two steps", with_args(ExecuteArgsView { steps: vec![step, step], ..args.clone() })),
        (
            "an execute of an execute",
            with_args(ExecuteArgsView {
                steps: vec![StepView { nested_calls: &nested_calls, ..step }],
                ..args.clone()
            }),
        ),
        (
            "a chained input",
            with_args(ExecuteArgsView { steps: vec![StepView { chained: Some(&chained), ..step }], ..args.clone() }),
        ),
        ("a relay fee", with_args(ExecuteArgsView { relay_fee: Some(1), ..args.clone() })),
        ("a principal", with_args(ExecuteArgsView { principal: Some(AccountSlot::new(0)), ..args.clone() })),
        ("a validity window", with_args(ExecuteArgsView { issued_at: 1, ..args.clone() })),
        ("another rent payer", with_payer(1)),
    ]
}

/// The proposer stores a message that is not one `execute` of one step. A vote's text says that
/// nothing checks it, a vote cannot name the honest `execute` for it, and a Vector vote fails.
#[test]
fn a_message_of_another_form_is_unchecked_and_a_vector_vote_on_it_fails() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    let honest = stored_message(&member.squads, NEXT_INDEX).unwrap();
    let messages = messages_of_another_form(&member.squads, &honest);

    for (index, (form, message)) in (NEXT_INDEX + 1..).zip(&messages) {
        store(&mut member.squads, index, message).unwrap();
        assert!(stored_read(&member.squads, index).unwrap().is_none(), "{form}");

        let plan = member.vote_plan(Vote::Approve, index).unwrap();
        assert!(plan.message.contains(NOT_CHECKED) && !plan.message.contains(CHECKED), "{form}: {}", plan.message);

        let refused = member.land(&plan).unwrap_err();
        assert!(refused.is(RegistryError::UncheckedOutput), "{form}: {refused}");
        assert_eq!(proposal_status(&member.squads, index), Some(ACTIVE), "{form}");

        let voter = member.squads.voter;
        let documents = vote_documents(&member.squads, Vote::Approve, index, &voter).unwrap();
        let lying = prepare_for_voter(&member.squads, &documents, &[honest.execute_data().unwrap().to_vec()]);
        assert!(lying.is_err_and(|failed| failed.error.contains("NestedCallDiffers")), "{form}");
    }
}

/// The stored `execute` sends 2 SOL. The text of a vote on it says 2 SOL. A vote that names the
/// `execute` of 1 SOL is refused by the planner, and by the registry when a client lands it anyway.
#[test]
fn a_vote_cannot_name_other_arguments_than_the_stored_ones() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let honest = proposed(&mut setup, &member).unwrap();
    let mut data = honest.execute_data().unwrap().to_vec();
    assert_eq!(replace_all(&mut data, &SOL.to_le_bytes(), &(2 * SOL).to_le_bytes()), 1);
    let index = NEXT_INDEX + 1;
    store(&mut setup, index, &honest.with_data(data.clone())).unwrap();

    let plan = vote_plan(&setup, Vote::Approve, index, &member.pubkey()).unwrap();
    assert!(plan.message.contains("transfer 2 SOL"), "{}", plan.message);

    let documents = vote_documents(&setup, Vote::Approve, index, &member.pubkey()).unwrap();
    let refused = prepare_for_voter(&setup, &documents, &[honest.execute_data().unwrap().to_vec()]);
    assert!(refused.is_err_and(|failed| failed.error.contains("NestedCallDiffers")));

    let mut lying = plan;
    let replaced: usize = lying
        .transaction
        .instructions
        .iter_mut()
        .map(|instruction| replace_all(&mut instruction.data, &data, honest.execute_data().unwrap()))
        .sum();
    assert_eq!(replaced, 1);

    let failed = send_plan(&mut setup.svm, &lying, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::NestedCallDiffers) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(proposal_status(&setup, index), Some(ACTIVE));
}

/// The overdrawn transfer of 1 SOL builds the same instructions as the stored transfer of 2 SOL, and
/// a vote names its intent and its documents in place of the stored ones. The registry refuses it,
/// because the vote's output is the hash of the stored `execute`.
#[test]
fn a_vote_cannot_name_another_intent_that_builds_the_same_instructions() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    propose_amount(&mut setup, &member, 2 * SOL).unwrap();
    let honest = stated_transfer(&setup, Transfer::Static, 2 * SOL).unwrap();
    let swapped = stated_transfer(&setup, Transfer::Overdrawn, SOL).unwrap();
    assert_eq!(honest.intent.len(), swapped.intent.len());

    let mut plan = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    let id = |implementation: &[u8]| *Implementation::parse(implementation).unwrap().id();
    let [honest_id, swapped_id] = [id(&honest.implementation), id(&swapped.implementation)];
    let renamed = [index_address, version_address]
        .map(|address| [honest_id, swapped_id].map(|id| address(DocumentKind::Implementation, &id)));

    for instruction in &mut plan.transaction.instructions {
        replace_all(&mut instruction.data, &honest.intent, &swapped.intent);

        for meta in &mut instruction.accounts {
            if let Some([_, to]) = renamed.iter().find(|[from, _]| *from == Some(meta.address)) {
                meta.address = to.unwrap();
            }
        }
    }

    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::NestedCallDiffers) && failed_in(&failed, &registry::ID), "{failed}");
}

/// A static transfer of `amount` from the vault, as a proposal states it.
pub(super) fn transfer_text(setup: &Setup, amount: u64) -> String {
    let inputs = format!(
        r#"{{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }}"#,
        setup.vault, setup.to,
    );

    stated_text("token.transfer", "system.token.transfer", &inputs)
}

fn propose_amount(setup: &mut Setup, member: &Keypair, amount: u64) -> Result<(), Failure> {
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
    catalog.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(report)?;
    let plan = propose(setup, catalog, &transfer_text(setup, amount), &member.pubkey(), &ProposalOptions::default())?;

    send_plan(&mut setup.svm, &plan, &[member]).map(drop)
}

/// The message that the transaction at `index` stores, from the plan of the same proposal.
fn stored_message(setup: &Setup, index: u64) -> Result<Compact, Failure> {
    let rent_payer = Some(setup.proposer.pubkey());
    let options = ProposalOptions { registry_rent_payer: rent_payer, ..ProposalOptions::at(index.saturating_add(1)) };
    let plan = propose_transfer(setup, &setup.proposer.pubkey(), Transfer::Static, &options)?;
    let message = Compact::of_plan(&plan)?;

    (message.execute_data()? == stored_data(setup, index)?)
        .then_some(message)
        .ok_or_else(|| failure("the proposals differ".to_owned()))
}

/// Squads passes an index account as writable. `execute` gives each account of the transfer the role
/// that the transfer's own build names.
#[test]
fn a_role_that_the_stored_message_raises_does_not_reach_the_transfer() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let honest = proposed(&mut setup, &member).unwrap();
    let index = NEXT_INDEX + 1;
    let mut raised = honest.clone();
    let interface = spec_address(&setup.organization.index(DocumentKind::Interface, "token.transfer"));
    let key = raised.keys.iter_mut().find(|key| key.address == interface).unwrap();
    assert_eq!(key.role, AccountRole::Readonly);
    key.role = AccountRole::Writable;
    store_and_approve(&mut setup, index, &raised).unwrap();

    execute_directly(&mut setup, index, &raised, &member).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// The arguments are the honest ones, and the stored accounts name another recipient. A vote reads
/// only the arguments. `execute` builds the transfer to the stated recipient, finds another address at
/// its position, and fails.
#[test]
fn a_stored_execute_with_other_accounts_fails_when_it_runs() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let honest = proposed(&mut setup, &member).unwrap();
    let index = NEXT_INDEX + 1;
    let other = Address::new_unique();
    let mut swapped = honest.clone();
    let to = spec_address(&setup.to);
    swapped.keys.iter_mut().find(|key| key.address == to).unwrap().address = spec_address(&other);
    store_and_approve(&mut setup, index, &swapped).unwrap();

    let failed = execute_directly(&mut setup, index, &swapped, &member).unwrap_err();
    assert!(failed.is(RegistryError::WrongRecipeAccount) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!([setup.to, other].map(|address| lamports(&setup.svm, &address)), [0; 2]);
}

/// The proposer stores the `execute` of a vote. A vote on it cannot show what the inner vote approves,
/// so the registry refuses it.
#[test]
fn a_vote_cannot_name_a_stored_vote() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let honest = proposed(&mut setup, &member).unwrap();
    let inner = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &member.pubkey()).unwrap();
    let [inner_step] = execute_args(execute_of(&inner)).steps[..] else { panic!("not one step") };
    let honest_args = execute_args(honest.execute_data().unwrap());
    let stored = ExecuteArgsView { steps: vec![inner_step], ..honest_args }.instruction_data().unwrap();
    // The stored message names the inner vote's accounts, with the vault as both payers.
    let mut inner_execute = inner.transaction.instructions[inner.intents[0].verify.unwrap()].clone();
    let vault = spec_address(&setup.vault);
    inner_execute.accounts.iter_mut().take(2).for_each(|payer| payer.address = vault);
    inner_execute.data.clone_from(&stored);
    let index = NEXT_INDEX + 1;
    store(&mut setup, index, &Compact::of_instruction(&inner_execute).unwrap()).unwrap();

    let documents = vote_documents(&setup, Vote::Approve, index, &member.pubkey()).unwrap();
    let call = stored_execute(&setup, index).unwrap();
    let refused = prepare_for_voter(&setup, &documents, std::slice::from_ref(&call)).unwrap_err();
    assert!(refused.error.contains("NestedIntent"), "{refused}");

    let mut plan = prepare_for_voter(&setup, &documents, &[]).unwrap();
    let nested_calls = NestedCallView { data: &stored, accounts: &[] }.bytes().unwrap();
    let args = execute_args(execute_of(&plan)).clone();
    let [step] = args.steps[..] else { panic!("not one step") };
    // The inner vote has the documents of the outer one.
    let accounts = [step.accounts, &step.accounts[..NESTED_DOCUMENT_ACCOUNTS]].concat();
    let steps = vec![StepView { nested_calls: &nested_calls, accounts: &accounts, ..step }];
    let data = ExecuteArgsView { steps, ..args }.instruction_data().unwrap();
    let position = plan.intents[0].verify.unwrap();
    plan.transaction.instructions[position].data = data;

    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::NestedIntent) && failed_in(&failed, &registry::ID), "{failed}");
}

/// A proposal cannot hold a vote, whose own output names another nested call.
#[test]
fn a_proposal_cannot_hold_a_vote() {
    let (setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let inputs = format!(
        r#"{{ "member": "{}", "multisig": "{}", "transactionIndex": "{TRANSACTION_INDEX}" }}"#,
        setup.vault, setup.multisig,
    );
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::MULTISIG_APPROVE).map_err(report).unwrap();
    catalog.compile_implementation(definitions::SQUADS_V4_APPROVE).map_err(report).unwrap();
    let vote = stated_text("multisig.approve@^2", "squads.v4.approve@^2", &inputs);

    let refused = propose(&setup, catalog, &vote, &member.pubkey(), &ProposalOptions::default()).unwrap_err();
    assert!(refused.to_string().contains("cannot state or hold another intent"), "{refused}");
}

/// The index and the version of the static transfer, then of the overdrawn one.
fn transfer_documents(setup: &Setup) -> [[SpecAddress; 2]; 2] {
    let id = |transfer| {
        let documents = stated_transfer(setup, transfer, SOL).unwrap();

        *Implementation::parse(&documents.implementation).unwrap().id()
    };

    [Transfer::Static, Transfer::Overdrawn].map(|transfer| {
        let id = id(transfer);

        [index_address, version_address].map(|address| address(DocumentKind::Implementation, &id).unwrap())
    })
}

/// Each account of the plan at `from` moves to `to`.
fn swap_accounts(plan: &mut Plan, from: SpecAddress, to: SpecAddress) {
    let metas = plan.transaction.instructions.iter_mut().flat_map(|instruction| instruction.accounts.iter_mut());
    metas.filter(|meta| meta.address == from).for_each(|meta| meta.address = to);
}

/// The stored `execute` does not name its documents. A vote whose nested call passes the index
/// and the version of another approved implementation renders another text, and fails, because the
/// vote's output binds the version accounts that the stored transaction names.
#[test]
fn a_vote_that_passes_another_implementation_version_fails() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    propose_amount(&mut setup, &member, 2 * SOL).unwrap();
    let mut plan = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    let [honest, overdrawn] = transfer_documents(&setup);
    honest.into_iter().zip(overdrawn).for_each(|(from, to)| swap_accounts(&mut plan, from, to));

    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::NestedCallDiffers) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}

/// A vote whose nested call passes another version of the interface fails for the same reason.
#[test]
fn a_vote_that_passes_another_interface_version_fails() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    propose_amount(&mut setup, &member, 2 * SOL).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    let newer = definitions::TOKEN_TRANSFER.replacen(r#""version": "1.1.0""#, r#""version": "1.2.0""#, 1);
    let document = catalog(&setup.organization).compile_interface(&newer).map_err(report).unwrap().bytes.clone();
    let version = setup.organization.publish(&mut setup.svm, "token.transfer", &document, None).unwrap();
    let static_transfer = stated_transfer(&setup, Transfer::Static, SOL).unwrap();
    let interface = *intents_spec::Interface::parse(&static_transfer.interface).unwrap().id();
    let honest = version_address(DocumentKind::Interface, &interface).unwrap();
    let mut swapped = plan.clone();
    swap_accounts(&mut swapped, honest, spec_address(&version));

    let failed = send_plan(&mut setup.svm, &swapped, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::NestedCallDiffers) && failed_in(&failed, &registry::ID), "{failed}");

    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
}

/// The stored transaction names the overdrawn implementation's version accounts, and the vote
/// renders the static transfer that the proposal showed. The vote's builder hashes the stored
/// version accounts, so its output is not the output that the vote states.
#[test]
fn a_stored_transaction_that_names_other_version_accounts_than_the_vote_fails() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    propose_amount(&mut setup, &member, 2 * SOL).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    let [honest, overdrawn] = transfer_documents(&setup);
    let transaction = solana(&squads::transaction_address(&spec_address(&setup.multisig), NEXT_INDEX).unwrap());
    let mut stored = setup.svm.get_account(&transaction).unwrap();
    for (from, to) in honest.into_iter().zip(overdrawn) {
        assert_eq!(replace_all(&mut stored.data, &from.0, &to.0), 1);
    }
    setup.svm.set_account(transaction, stored).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::WrongOutputs) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}

/// A proposal stores the accounts that its nested call states. Accounts that name the overdrawn
/// implementation's index and version, beside the static transfer's documents that the text
/// renders, fail.
#[test]
fn a_proposal_that_stores_other_version_accounts_than_its_text_fails() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let plan = propose_plan(&setup, &member.pubkey()).unwrap();
    let [honest, overdrawn] = transfer_documents(&setup);
    let renamed = |meta: &AccountMetaV1| {
        let at = honest.iter().position(|address| *address == meta.address);

        AccountMetaV1 { address: at.map_or(meta.address, |at| overdrawn[at]), ..*meta }
    };
    let execute = execute_args(execute_of(&plan)).clone();
    let [step] = execute.steps[..] else { panic!("not one step") };
    let call = NestedCallView::parse(step.nested_calls).unwrap();
    let accounts: Vec<AccountMetaV1> = call.accounts.iter().map(renamed).collect();
    assert_ne!(accounts, call.accounts);
    let nested_calls = NestedCallView { accounts: &accounts, ..call }.bytes().unwrap();
    let swapped = crate::intents::with_steps(&plan, |step| StepView { nested_calls: &nested_calls, ..step }).unwrap();

    let failed = send_plan(&mut setup.svm, &swapped, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::NestedCallDiffers) && failed_in(&failed, &registry::ID), "{failed}");

    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
}
