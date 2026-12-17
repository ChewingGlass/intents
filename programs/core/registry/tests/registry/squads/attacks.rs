//! The shapes of the attacks that an audit proved against stored Squads checks, one test each.
//! Each shape is refused, so a change that lets one through fails here.
//!
//! | Shape | Refused by |
//! | :-- | :-- |
//! | An output intent builds the instructions but is not what the checks verify | `begin_intent` of the vote |
//! | The stored message raises a write that no check states | the vote, the registry's guards |

use anchor_v2_testing::{Keypair, Signer};
use intents_engine::{index_address, version_address};
use intents_spec::wire::DocumentKind;
use intents_spec::{AccountRole, Intent};
use intents_squads::ALL_PERMISSIONS;

use super::checked::{execute_directly, failed_in, store_and_approve, Compact};
use super::*;
use crate::svm::send_plan;
use crate::token::{associated_token_account, set_mint, set_token_account};

/// A transfer of `amount` lamports from the vault, proposed at the next index, and the stored
/// message.
fn proposed_transfer(setup: &mut Setup, member: &Keypair, amount: u64) -> Result<Compact, Failure> {
    let inputs = format!(
        r#"{{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }}"#,
        setup.vault, setup.to,
    );
    let transaction = stated_text("token.transfer", "system.token.transfer", &inputs);
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
    catalog.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(report)?;
    let plan = propose(setup, catalog, &transaction, &member.pubkey(), &ProposalOptions::default())?;
    send_plan(&mut setup.svm, &plan, &[member])?;

    Compact::of_plan(&plan)
}

/// The overdrawn transfer of 1 SOL builds the same instructions as the stored transfer of 2 SOL, and
/// a vote names it as the output intent in place of the stored check's intent. `begin_intent` refuses
/// it, because the vote's output binds what the check verifies.
#[test]
fn a_output_intent_that_builds_the_instructions_is_not_what_the_check_verifies() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    proposed_transfer(&mut setup, &member, 2 * SOL).unwrap();
    let honest = output_intent_documents(&setup, Transfer::Static, 2 * SOL).unwrap();
    let swapped = output_intent_documents(&setup, Transfer::Overdrawn, SOL).unwrap();
    assert_eq!(honest.intent.len(), swapped.intent.len());

    let documents = vote_documents(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    let mut plan =
        prepare_for_voter(&setup, &documents, &[honest.as_output_intent(spec_address(&setup.vault))]).unwrap();
    let id = |intent: &[u8]| *Intent::parse(intent).unwrap().implementation();
    let [honest_id, swapped_id] = [id(&honest.intent), id(&swapped.intent)];
    let renamed = [
        (
            index_address(DocumentKind::Implementation, &honest_id),
            index_address(DocumentKind::Implementation, &swapped_id),
        ),
        (
            version_address(DocumentKind::Implementation, &honest_id),
            version_address(DocumentKind::Implementation, &swapped_id),
        ),
    ];

    for instruction in &mut plan.transaction.instructions {
        replace_all(&mut instruction.data, &honest.intent, &swapped.intent);

        for meta in &mut instruction.accounts {
            if let Some((_, to)) = renamed.iter().find(|(from, _)| *from == Some(meta.address)) {
                meta.address = to.unwrap();
            }
        }
    }

    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(failed.is(registry::RegistryError::OutputIntentDiffers) && failed_in(&failed, &registry::ID), "{failed}");
}

/// A token transfer from the vault to `to`, whose token account exists, as a proposal's stated
/// intent or as a vote's output intent.
fn token_transfer_inputs(setup: &mut Setup) -> Result<String, Failure> {
    let (vault, to, mint) = (setup.vault, setup.to, Address::new_unique());
    set_mint(&mut setup.svm, &mint, 6)?;
    set_token_account(&mut setup.svm, &associated_token_account(&vault, &mint), &mint, &vault, 1_000)?;
    set_token_account(&mut setup.svm, &associated_token_account(&to, &mint), &mint, &to, 0)?;

    Ok(format!(r#"{{ "from": "{vault}", "to": "{to}", "mint": "{mint}", "amount": "10" }}"#))
}

/// A member stores a proposed token transfer with the recipient's wallet made writable in the
/// message, which the transfer names readonly, so Squads runs the transfer with it writable. The
/// vote binds the message's roles, so no output intent matches it, and the registry guards the raised
/// write, which the stored check's guarded accounts leave out.
#[test]
fn a_stored_message_raises_a_write_that_no_check_states() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let inputs = token_transfer_inputs(&mut setup).unwrap();
    let transaction = stated_text("token.transfer", "splToken.transfer", &inputs);
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report).unwrap();
    catalog.compile_implementation(definitions::SPL_TOKEN_TRANSFER).map_err(report).unwrap();
    let plan = propose(&setup, catalog, &transaction, &member.pubkey(), &ProposalOptions::default()).unwrap();
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    let honest = Compact::of_plan(&plan).unwrap();

    let index = NEXT_INDEX + 1;
    let mut raised = honest.at_index(index, &setup).unwrap();
    let to = spec_address(&setup.to);
    let key = raised.keys.iter_mut().find(|key| key.address == to).unwrap();
    assert_eq!(key.role, AccountRole::Readonly);
    key.role = AccountRole::Writable;
    store_and_approve(&mut setup, index, &raised).unwrap();

    let output_intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
             "implementation": "chewing.glass/splToken.transfer@^1", "inputs": {inputs} }}"#
    );
    let output_intent = compile(
        &setup.organization,
        definitions::TOKEN_TRANSFER,
        definitions::SPL_TOKEN_TRANSFER,
        &output_intent,
        &setup.vault,
    )
    .unwrap();
    let documents = vote_documents(&setup, Vote::Execute, index, &member.pubkey()).unwrap();
    let vote = prepare_for_voter(&setup, &documents, &[output_intent.as_output_intent(spec_address(&setup.vault))]);
    assert!(vote.is_err_and(|failed| failed.to_string().contains("OutputIntentDiffers")));

    let failed = execute_directly(&mut setup, index, &raised, &member).unwrap_err();
    assert!(failed.is(registry::RegistryError::WrongGuardedAccounts) && failed_in(&failed, &registry::ID), "{failed}");
}
