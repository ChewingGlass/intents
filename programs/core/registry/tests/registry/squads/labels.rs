//! A Vector account's text prints the labels of the vault's own book, and only those (`DESIGN.md`, 4.5).

use anchor_lang::prelude::ProgramError;
use anchor_lang::solana_program::instruction::Instruction;
use anchor_lang::Address;
use anchor_v2_testing::Signer;
use intents_planner::{IntentDocuments, Plan, PlanRequest};
use intents_registry_client as registry_client;
use intents_spec::registry::labels::{KindV1, LabelV1, LabelsHeaderV1, LABELS_DISCRIMINATOR, OWN_BOOK_NAME_HASH};
use intents_spec::wire::PodU16;
use intents_squads::{INITIATE, VOTE};
use registry::RegistryError;

use super::*;
use crate::intents::spec_address;
use crate::vector::verify_error;
use crate::wrong_accounts::other_layouts;

/// Writes the book of `owner` with `labels`. A vault is a PDA and cannot sign `add_labels`, so the
/// test writes the account that the registry would.
pub(super) fn write_book(
    setup: &mut Setup,
    owner: &Address,
    labels: &[(Address, &str)],
) -> Result<intents_spec::Address, Failure> {
    let book = registry_client::labels_address(&spec_address(owner), "").map_err(|error| failure(error.to_string()))?;
    let header = LabelsHeaderV1 {
        authority: spec_address(owner),
        owner: spec_address(owner),
        name_hash: OWN_BOOK_NAME_HASH,
        kind_count: 1,
        ..LabelsHeaderV1::default()
    };
    let kind = KindV1::new("wallet").map_err(|error| failure(error.to_string()))?;
    let entries = labels
        .iter()
        .map(|(address, label)| {
            LabelV1::new(&spec_address(owner), spec_address(address), intents_spec::wire::Index::new(0), label)
                .map_err(|error| failure(error.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let tail = [bytemuck::bytes_of(&kind), bytemuck::cast_slice(&entries)].concat();
    let len = u32::try_from(tail.len()).map_err(|error| failure(error.to_string()))?.to_le_bytes();
    let data = [&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &len, &tail].concat();
    let account = solana_account::Account {
        lamports: setup.svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: registry::ID,
        executable: false,
        rent_epoch: 0,
    };
    setup.svm.set_account(solana(&book), account).map_err(|error| failure(format!("{error:?}")))?;

    Ok(book)
}

/// The approve vote of the Vector account's vault, planned with `book` as the signer's book.
fn labeled_vote(setup: &Setup, fee_payer: &Address, book: intents_spec::Address) -> Result<Plan, Failure> {
    let documents = vote_documents(setup, Vote::Approve, NEXT_INDEX, fee_payer)?;
    let stored = [stored_execute(setup, NEXT_INDEX)?];
    let request = PlanRequest {
        intents: vec![IntentDocuments { nested: &stored, ..documents.as_intent() }],
        labels: Some(book),
        ..documents.request()
    };

    prepare_voter_request(setup, request)
}

/// A member that proposed the stored transfer at the next index, which a Vector check requires.
fn voting_member() -> Result<Member, Failure> {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE | VOTE)?;
    member.propose(NEXT_INDEX)?;

    Ok(member)
}

/// The owner reads the whole vote in the vault's labels, the stored transaction included: the
/// multisig, the voting vault, the multisig's vault under the owner's own name in place of the
/// derived one, and the recipient.
#[test]
fn a_vector_vote_prints_the_vaults_labels_in_the_stored_transaction() {
    let mut member = voting_member().unwrap();
    let fee_payer = member.payer().pubkey();
    let setup = &mut member.squads;
    let voter = setup.voter;
    let labels = [(setup.multisig, "Ops multisig"), (voter, "my vault"), (setup.vault, "treasury"), (setup.to, "Bob")];
    let book = write_book(setup, &voter, &labels).unwrap();

    let plan = labeled_vote(&member.squads, &fee_payer, book).unwrap();
    assert_eq!(
        plan.intents[0].labels.as_ref().map(|labels| labels.hints.clone()),
        Some([0, 1, 2, 3].map(PodU16::new).to_vec())
    );

    let text = member.text(&plan).unwrap();
    let read = format!(
        "approve tx 2 of \"Ops multisig\" as \"my vault\"\n  {SYSTEM_TRANSFER_ID}\n  transfer 1 SOL from treasury to Bob\n  {CHECKED}\n\n"
    );
    assert!(text.contains(&read), "{text}");

    member.land(&plan).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}

/// A planner that names another book could print a label that its owner chose. The planner refuses
/// it, and the registry refuses it onchain when a planner names it anyway.
#[test]
fn a_vector_member_refuses_labels_from_another_book() {
    let mut member = voting_member().unwrap();
    let fee_payer = member.payer().pubkey();
    let setup = &mut member.squads;
    let multisig = setup.multisig;
    let voter = setup.voter;
    let foreign = write_book(setup, &Address::new_unique(), &[(multisig, "Ops multisig")]).unwrap();

    let refused = labeled_vote(&member.squads, &fee_payer, foreign).unwrap_err();
    assert!(refused.error.contains("NotTheSignersBook"), "{}", refused.error);

    let own = write_book(&mut member.squads, &voter, &[(multisig, "Ops multisig")]).unwrap();
    let plan = labeled_vote(&member.squads, &fee_payer, own).unwrap();
    let mut instructions = member.signed(&plan).unwrap();
    assert!(swap_book(&mut instructions, &own, &foreign) > 0, "the call names no book");

    let failed = member.send(&instructions).unwrap_err();
    assert_eq!(failed.error, verify_error(RegistryError::WrongLabelHint), "{failed}");
    assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}

/// Names `to` in place of the book `from` in each instruction, as a planner that skips the offchain
/// check would.
fn swap_book(instructions: &mut [Instruction], from: &intents_spec::Address, to: &intents_spec::Address) -> usize {
    let (from, to) = (solana(from), solana(to));

    instructions
        .iter_mut()
        .map(|instruction| {
            let changed = instruction
                .accounts
                .iter_mut()
                .filter(|meta| meta.pubkey == from)
                .map(|meta| {
                    meta.pubkey = to;

                    1
                })
                .sum::<usize>();

            changed.saturating_add(replace_all(&mut instruction.data, from.as_ref(), to.as_ref()))
        })
        .sum()
}

/// A label that changes after the owner signs renders other text, so the owner's signature does not
/// cover it. A failed simulation still holds the text that the registry rendered, so a service can
/// tell the changed text from a bad signature. The registry also refuses an account at the book's
/// address that is not a book.
#[test]
fn a_label_that_changes_after_signing_fails_closed() {
    let mut member = voting_member().unwrap();
    let fee_payer = member.payer().pubkey();
    let setup = &mut member.squads;
    let multisig = setup.multisig;
    let voter = setup.voter;
    write_book(setup, &voter, &[(multisig, "Ops multisig")]).unwrap();

    let book = registry_client::labels_address(&spec_address(&voter), "").unwrap();
    let plan = labeled_vote(&member.squads, &fee_payer, book).unwrap();
    let instructions = member.signed(&plan).unwrap();

    for other in other_layouts() {
        member.squads.svm.set_account(solana(&book), other).unwrap();
        let failed = member.send(&instructions).unwrap_err();
        let refusals = [ProgramError::InvalidAccountData, ProgramError::IllegalOwner].map(verify_error);
        assert!(refusals.contains(&failed.error), "{failed}");
    }

    write_book(&mut member.squads, &voter, &[(multisig, "Our multisig")]).unwrap();

    let payer = member.payer();
    let (program, rendered) = simulated_return_data(&member.squads.svm, &instructions, &[&payer]).unwrap();
    let rendered = String::from_utf8(rendered).unwrap();
    assert_eq!(program, registry::ID);
    assert!(rendered.contains("\"Our multisig\"") && !rendered.contains("Ops multisig"), "{rendered}");
    assert!(member.text(&plan).unwrap().contains("\"Ops multisig\""));

    let failed = member.send(&instructions).unwrap_err();
    assert_eq!(failed.error, verify_error(intents_vector_text::VectorTextError::WrongSignature), "{failed}");
    assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}

/// An older vault's book lacks the entry for the vault itself. Its owner adds `Vault 0` with
/// `labels.add`, and the planner fails the add for any other address.
#[test]
fn the_owner_labels_a_vault_vault_0() {
    let mut member = voting_member().unwrap();
    let vault = member.squads.voter;
    write_book(&mut member.squads, &vault, &[]).unwrap();
    let interface = read("interfaces/labels.add").unwrap();
    let implementation = read("implementations/intents.labels.add").unwrap();
    let fee_payer = member.payer().pubkey();
    let plan_add = |setup: &Setup, address: &Address| {
        let intent = format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/labels.add@^1",
                 "implementation": "chewing.glass/intents.labels.add@^1",
                 "inputs": {{ "owner": "{vault}", "addresses": ["{address}"], "labels": ["Vault 0"], "kinds": ["wallet"] }} }}"#
        );
        let documents =
            compile(&setup.organization, &interface, &implementation, &intent, &fee_payer)?.with_rent_payer(&fee_payer);

        prepare_for_voter(setup, &documents, &[])
    };

    let refused = plan_add(&member.squads, &Address::new_unique()).unwrap_err();
    assert!(refused.error.contains("names only the owner of its book"), "{}", refused.error);

    let plan = plan_add(&member.squads, &vault).unwrap();
    member.land(&plan).unwrap();
    let book = registry_client::labels_address(&spec_address(&vault), "").unwrap();
    let data = member.squads.svm.get_account(&solana(&book)).unwrap().data;
    let labels = intents_spec::registry::labels::Labels::parse(&data).unwrap();
    let vault = spec_address(&vault);
    let entry = labels.position(&vault).and_then(|position| labels.hinted(position, &vault)).map(|entry| entry.label());
    assert_eq!(entry, Some(Ok("Vault 0")));
}
