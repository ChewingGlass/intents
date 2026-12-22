//! `chewing.glass/squads.v4.propose`: a keypair or a Vector account proposes the transfer at the next index.
//! The stored transaction then holds the intent, so a vote on it shows the same text.

use anchor_v2_testing::Signer;
use intents_squads::{EXECUTE, INITIATE, VOTE};

use super::checked::Compact;
use super::*;
use crate::svm::send_plan;

#[test]
fn a_member_proposes_a_transaction_that_the_message_names() {
    let (mut setup, proposer) = keypair_setup(INITIATE | VOTE).unwrap();

    let plan = propose_plan(&setup, &proposer.pubkey()).unwrap();
    let expected = format!("propose tx 2 of {} as {}{}\n\n", setup.multisig, setup.voter, setup.transfer_block());
    assert!(plan.message.contains(&expected), "{}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&proposer]).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));

    let vote = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &proposer.pubkey()).unwrap();
    send_plan(&mut setup.svm, &vote, &[&proposer]).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(APPROVED));
}

/// The test builder builds the stated transfer, over a round that asks for an extra account. The
/// stored `execute` calls the test builder again when the proposal runs.
#[test]
fn a_member_proposes_an_intent_that_a_builder_builds() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE | EXECUTE).unwrap();

    let plan = propose_plan_of(&setup, &member.pubkey(), Transfer::Builder).unwrap();
    let expected = format!("propose tx 2 of {}", setup.multisig);
    assert!(plan.message.contains(&expected), "{}", plan.message);
    assert!(
        plan.message.contains(&format!("transfer 1 SOL from {} to {}", setup.vault_label(), setup.to)),
        "{}",
        plan.message
    );
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();

    let vote = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &vote, &[&member]).unwrap();
    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &execute, &[&member]).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// The owner reads the transfer in the text that they sign, and the Vector account pays the rent.
#[test]
fn a_vector_member_proposes_a_transaction_that_its_owner_read() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE).unwrap();
    let fee_payer = member.payer().pubkey();
    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), ..ProposalOptions::default() };
    let plan = propose_transfer(&member.squads, &fee_payer, Transfer::Static, &options).unwrap();
    let text = member.text(&plan).unwrap();

    let setup = &member.squads;
    let read = format!("propose tx 2 of {} as {}{}\n\n", setup.multisig, setup.voter, setup.transfer_block());
    assert!(text.contains(&read), "{text}");
    assert!(Setup::fits_a_ledger(&text), "{} bytes", text.len());

    member.land(&plan).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
}

/// The nested call sends 2 SOL, and the intent that the proposal states sends 1 SOL.
#[test]
fn a_nested_call_of_another_intent_than_the_stated_one_is_refused() {
    let (mut setup, proposer) = keypair_setup(INITIATE).unwrap();
    let plan = propose_plan(&setup, &proposer.pubkey()).unwrap();
    let message = Compact::of_plan(&plan).unwrap();
    let honest = message.execute_data().unwrap();
    let mut other = honest.to_vec();
    assert_eq!(replace_all(&mut other, &SOL.to_le_bytes(), &(2 * SOL).to_le_bytes()), 1);

    let mut lying = plan;
    let instructions = &mut lying.transaction.instructions;
    let replaced: usize =
        instructions.iter_mut().map(|instruction| replace_all(&mut instruction.data, honest, &other)).sum();
    assert_eq!(replaced, 1);

    let failed = send_plan(&mut setup.svm, &lying, &[&proposer]).unwrap_err();
    assert!(failed.is(registry::RegistryError::NestedCallDiffers), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), None);
}

/// A Vector account's proposal of a transfer that the test builder builds runs three programs deep:
/// the Vector program, the registry, and the Squads builder or the test builder.
#[test]
fn a_vector_member_proposes_an_intent_that_a_builder_builds() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE).unwrap();
    let fee_payer = member.payer().pubkey();
    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), ..ProposalOptions::default() };
    let plan = propose_transfer(&member.squads, &fee_payer, Transfer::Builder, &options).unwrap();
    let text = member.text(&plan).unwrap();
    let setup = &member.squads;
    assert!(text.contains(&format!("transfer 1 SOL from {} to {}", setup.vault_label(), setup.to)), "{text}");

    member.land(&plan).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
}

/// The stated transfer from ephemeral signer 0 pays the vault, which the outer recipe names as the
/// stated payer. The registry and the planner parse the stated intent with the same payer, so both
/// pass the vault to the test builder as an account that signs the intent, and the proposal lands.
#[test]
fn a_stated_builder_that_names_the_stated_payer_is_proposed() {
    let (mut setup, member) = keypair_setup(INITIATE).unwrap();
    let transaction = intents_squads::transaction_address(&spec_address(&setup.multisig), NEXT_INDEX).unwrap();
    let sender = solana(&intents_squads::ephemeral_signer_address(&transaction, 0).unwrap());
    let inputs = format!(
        r#"{{ "from": "{sender}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{SOL}" }}"#,
        setup.vault,
    );
    let transaction = stated_text("token.transfer", Transfer::Builder.name(), &inputs);
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).unwrap();
    catalog.compile_implementation(Transfer::Builder.implementation()).unwrap();

    let plan = propose(&setup, catalog, &transaction, &member.pubkey(), &ProposalOptions::default()).unwrap();
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
}

/// The vault is a member of another multisig, which has a transaction to vote on. The runtime refuses
/// a call of Squads by a stored `execute`, because Squads runs that `execute`.
#[test]
fn a_proposal_of_a_vote_in_another_multisig_is_refused() {
    let (mut setup, member) = keypair_setup(INITIATE).unwrap();
    let vote = vote_of_the_vault(&mut setup).unwrap();
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(&read("interfaces/multisig.reject").unwrap()).unwrap();
    catalog.compile_implementation(&read("implementations/squads.v4.reject").unwrap()).unwrap();

    let refused = propose(&setup, catalog, &vote, &member.pubkey(), &ProposalOptions::default()).unwrap_err();

    assert!(refused.to_string().contains("StoredExecuteReenters"), "{refused}");
}

/// The rejection by the vault of a transaction of another multisig, as a proposal states it.
pub(super) fn vote_of_the_vault(setup: &mut Setup) -> Result<String, Failure> {
    let proposer = setup.proposer.insecure_clone();
    let vault = squads::Member { key: spec_address(&setup.vault), permissions: VOTE };
    let multisig = create_multisig(&mut setup.svm, &proposer, vault, &setup.treasury)?;
    let transfer = [system_transfer(&solana(&squads::vault_address(&multisig).map_err(failure)?), &setup.to, SOL)];
    let stored = VaultTransaction {
        multisig: &multisig,
        index: TRANSACTION_INDEX,
        proposer: &spec_address(&proposer.pubkey()),
        instructions: &transfer,
    };
    send(&mut setup.svm, &proposer, &stored.create().map_err(failure)?, &[&proposer])?;
    let inputs = format!(
        r#"{{ "member": "{}", "multisig": "{}", "transactionIndex": "{TRANSACTION_INDEX}" }}"#,
        setup.vault,
        solana(&multisig),
    );

    Ok(stated_text("multisig.reject", "squads.v4.reject", &inputs))
}
