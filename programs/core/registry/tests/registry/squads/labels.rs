//! A Vector account's text prints the labels of the vault's own book, and only those (`DESIGN.md`, 4.5).

use anchor_lang::prelude::ProgramError;
use anchor_lang::solana_program::instruction::Instruction;
use anchor_lang::Address;
use anchor_v2_testing::Signer;
use intents_planner::{IntentDocuments, Plan, PlanRequest};
use intents_registry_client as registry_client;
use intents_spec::registry::labels::{KindV1, LabelV1, LabelsHeaderV1, LABELS_DISCRIMINATOR, OWN_BOOK_NAME_HASH};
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
    let mut entries = labels
        .iter()
        .map(|(address, label)| {
            LabelV1::new(&spec_address(owner), spec_address(address), intents_spec::wire::Index::new(0), label)
                .map_err(|error| failure(error.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.address.0);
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
    assert_eq!(plan.intents[0].labels.as_ref().map(|labels| labels.book), Some(book));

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
    assert_eq!(failed.error, verify_error(RegistryError::WrongLabelBook), "{failed}");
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

/// A text prints the vault as `my vault` with no entry of its book, so no text adds an own label: the
/// planner refuses `Vault 0` as the text of `labels.add`, for the vault and for any other address.
/// The vault takes another label.
#[test]
fn no_text_adds_an_own_label() {
    let mut member = voting_member().unwrap();
    let vault = member.squads.voter;
    write_book(&mut member.squads, &vault, &[]).unwrap();
    let interface = read("interfaces/labels.add").unwrap();
    let implementation = read("implementations/intents.labels.add").unwrap();
    let fee_payer = member.payer().pubkey();
    let plan_add = |setup: &Setup, address: &Address, label: &str| {
        let intent = format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/labels.add@^1",
                 "implementation": "solana.org/intents.labels.add@^1",
                 "inputs": {{ "owner": "{vault}", "addresses": ["{address}"], "labels": ["{label}"], "kinds": ["wallet"] }} }}"#
        );
        let documents =
            compile(&setup.organization, &interface, &implementation, &intent, &fee_payer)?.with_rent_payer(&fee_payer);

        prepare_for_voter(setup, &documents, &[])
    };

    for address in [Address::new_unique(), vault] {
        let refused = plan_add(&member.squads, &address, "Vault 0").unwrap_err();
        assert!(refused.error.contains("OwnLabelText"), "{}", refused.error);
    }

    let plan = plan_add(&member.squads, &vault, "Ops vault").unwrap();
    member.land(&plan).unwrap();
    let book = registry_client::labels_address(&spec_address(&vault), "").unwrap();
    let data = member.squads.svm.get_account(&solana(&book)).unwrap().data;
    let labels = intents_spec::registry::labels::Labels::parse(&data).unwrap();
    assert_eq!(labels.label_of(&spec_address(&vault)), Some("Ops vault"));
}

const MEMO_TRANSFER: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/system/token/transfer/memo.json");

/// The vault's SOL send with `memo`, as a proposal holds it.
fn memo_send(setup: &Setup, memo: &str) -> String {
    let inputs = format!(
        r#"{{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{SOL}", "memo": "{memo}" }}"#,
        setup.vault, setup.to,
    );

    stated_text("token.transfer", "system.token.transfer.memo", &inputs)
}

/// A stored transaction whose memo reads as an own label, as a proposal from before the refusal holds
/// it. The nested text of a vote prints it, so the planner refuses the vote, and a new proposal of it.
/// A vote that the planner planned before states the outputs that it read from the stored call, so
/// it fails with `WrongOutputs`.
#[test]
fn a_vote_on_a_stored_memo_that_reads_as_an_own_label_is_refused() {
    let mut member = Member::new(Scoping::Open).unwrap();
    let fee_payer = member.payer().pubkey();
    let memo_catalog = |setup: &Setup| {
        let mut catalog = catalog(&setup.organization);
        catalog.compile_interface(definitions::TOKEN_TRANSFER).unwrap();
        catalog.compile_implementation(MEMO_TRANSFER).unwrap();

        catalog
    };
    let setup = &mut member.squads;
    let memo = memo_catalog(setup).compile_implementation(MEMO_TRANSFER).unwrap().bytes.clone();
    let interface_index = setup.organization.index(DocumentKind::Interface, "token.transfer");
    let memo_index = setup.organization.index(DocumentKind::Implementation, "system.token.transfer.memo");
    setup.organization.publish(&mut setup.svm, "system.token.transfer.memo", &memo, Some(interface_index)).unwrap();
    let version = crate::fixture::DocumentTarget::of(&memo).unwrap().version;
    let approval = setup.organization.approval(&interface_index, &memo_index);
    setup.organization.approve(&mut setup.svm, &approval, &version).unwrap();

    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), ..ProposalOptions::default() };
    let refused = propose(
        &member.squads,
        memo_catalog(&member.squads),
        &memo_send(&member.squads, "my vault"),
        &fee_payer,
        &options,
    );
    assert!(format!("{:?}", refused.unwrap_err()).contains("OwnLabelText"));

    let shown = memo_send(&member.squads, "my vaulx");
    let plan = propose(&member.squads, memo_catalog(&member.squads), &shown, &fee_payer, &options).unwrap();
    member.land(&plan).unwrap();
    let vote = member.vote_plan(Vote::Approve, NEXT_INDEX).unwrap();

    let index = NEXT_INDEX.to_le_bytes();
    let seeds: [&[u8]; 4] = [b"multisig", &member.squads.multisig.to_bytes(), b"transaction", &index];
    let stored = Address::find_program_address(&seeds, &solana(&squads::SQUADS_PROGRAM)).0;
    let mut account = member.squads.svm.get_account(&stored).unwrap();
    let at = account.data.windows(8).position(|window| window == b"my vaulx").unwrap();
    account.data[at..at + 8].copy_from_slice(b"my vault");
    member.squads.svm.set_account(stored, account).unwrap();

    let planned = member.vote_plan(Vote::Approve, NEXT_INDEX).unwrap_err();
    assert!(format!("{planned:?}").contains("OwnLabelText"), "{planned:?}");
    let stale = member.land(&vote).unwrap_err();
    assert!(stale.is(RegistryError::WrongOutputs), "{stale}");
}
