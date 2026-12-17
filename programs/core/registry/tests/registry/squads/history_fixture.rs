//! Records the Vector execute of a labeled Squads proposal for the history tests of the service:
//! the `getTransaction` answer with the transaction in base64, and each account that renders its
//! calls, as `getMultipleAccounts` answers it. Run it after a change that moves either:
//!
//! `cargo test -p registry --test registry squads::history_fixture -- --ignored`
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    reason = "the helpers panic like the tests that call them"
)]

use std::collections::BTreeMap;

use anchor_v2_testing::{Message, VersionedMessage, VersionedTransaction};
use intents_planner::{
    render_landed_call, Account, AccountMap, IntentDocuments, LandedCall, LandedCallStep, PlanRequest,
};
use serde_json::{json, Value};

use super::labels::write_book;
use super::*;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tooling/service/src/services/history/fixtures");
const MAX_ROUNDS: usize = 8;

fn encode(bytes: &[u8], alphabet: &[u8], base: usize) -> String {
    let zeros = bytes.iter().take_while(|byte| **byte == 0).count();
    let mut digits: Vec<usize> = Vec::new();

    for byte in bytes {
        let mut carry = usize::from(*byte);
        for digit in digits.iter_mut() {
            carry += *digit * 256;
            *digit = carry % base;
            carry /= base;
        }

        while carry > 0 {
            digits.push(carry % base);
            carry /= base;
        }
    }

    let leading = alphabet.first().copied().map(char::from).unwrap_or_default();
    let tail = digits.iter().rev().map(|digit| char::from(alphabet[*digit]));

    core::iter::repeat_n(leading, zeros).chain(tail).collect()
}

fn base58(bytes: &[u8]) -> String {
    encode(bytes, b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz", 58)
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();

    for chunk in bytes.chunks(3) {
        let group = chunk.iter().enumerate().fold(0u32, |group, (at, byte)| group | u32::from(*byte) << (16 - 8 * at));
        for at in 0..4 {
            match at <= chunk.len() {
                true => text.push(char::from(ALPHABET[(group >> (18 - 6 * at) & 63) as usize])),
                false => text.push('='),
            }
        }
    }

    text
}

/// The registry calls of a landed transaction in the order that they ran: top-level, then inner.
fn registry_calls(
    message: &VersionedMessage,
    meta: &anchor_v2_testing::litesvm::types::TransactionMetadata,
) -> Vec<(Vec<u8>, Vec<intents_spec::Address>)> {
    let keys = message.static_account_keys();
    let call = |program: u8, accounts: &[u8], data: &[u8]| {
        (keys[usize::from(program)] == registry::ID).then(|| {
            (data.to_vec(), accounts.iter().map(|index| spec_address(&keys[usize::from(*index)])).collect::<Vec<_>>())
        })
    };

    message
        .instructions()
        .iter()
        .enumerate()
        .flat_map(|(position, top)| {
            let inner = meta.inner_instructions.get(position).into_iter().flatten();
            let made = inner.filter_map(|inner| {
                call(inner.instruction.program_id_index, &inner.instruction.accounts, &inner.instruction.data)
            });

            call(top.program_id_index, &top.accounts, &top.data).into_iter().chain(made).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
#[ignore = "writes the fixtures of the service's history tests"]
fn record_the_labeled_vector_execute() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();

    let fee_payer = member.payer().pubkey();
    let voter = member.squads.voter;
    let multisig = member.squads.multisig;
    let (vault, to) = (member.squads.vault, member.squads.to);
    let labels = [(multisig, "Ops multisig"), (voter, "my vault"), (vault, "treasury"), (to, "Bob")];
    let book = write_book(&mut member.squads, &voter, &labels).unwrap();

    let documents = vote_documents(&member.squads, Vote::Execute, NEXT_INDEX, &fee_payer).unwrap();
    let output_intent = output_intent_documents(&member.squads, Transfer::Static, SOL).unwrap();
    let output_intents = [output_intent.as_output_intent(spec_address(&vault))];
    let request = PlanRequest {
        intents: vec![IntentDocuments { output_intents: &output_intents, ..documents.as_intent() }],
        labels: Some(book),
        ..documents.request()
    };
    let plan = intents_program_testing::prepare_request(&member.squads.svm, &request, Vec::new()).unwrap();
    let instructions = member.signed(&plan).unwrap();

    let payer = member.payer();
    let svm = &mut member.squads.svm;
    let message = Message::new_with_blockhash(&instructions, Some(&payer.pubkey()), &svm.latest_blockhash());
    let message = VersionedMessage::Legacy(message);
    let transaction = VersionedTransaction::try_new(message.clone(), &[&payer]).unwrap();
    let wire = [&[1u8][..], transaction.signatures[0].as_ref(), &message.serialize()].concat();
    let meta = svm.send_transaction(transaction).unwrap();

    let inner: Vec<Value> = meta
        .inner_instructions
        .iter()
        .enumerate()
        .filter(|(_, group)| !group.is_empty())
        .map(|(index, group)| {
            let instructions: Vec<Value> = group
                .iter()
                .map(|inner| {
                    let instruction = &inner.instruction;

                    json!({
                        "programIdIndex": instruction.program_id_index,
                        "accounts": instruction.accounts,
                        "data": base58(&instruction.data),
                    })
                })
                .collect();

            json!({ "index": index, "instructions": instructions })
        })
        .collect();
    let answer = json!({
        "slot": 1,
        "blockTime": 1_796_418_101,
        "transaction": [base64(&wire), "base64"],
        "meta": {
            "err": null,
            "innerInstructions": inner,
            "loadedAddresses": { "writable": [], "readonly": [] },
        },
    });

    let calls = registry_calls(&message, &meta);
    let parsed: Vec<LandedCall<'_>> =
        calls.iter().filter_map(|(data, accounts)| LandedCall::parse(data, accounts).unwrap()).collect();
    let [execute, stored] = parsed.as_slice() else { panic!("expected two intent calls, found {}", parsed.len()) };
    let nested = stored.with_labels_of(execute);

    let mut recorded: BTreeMap<String, Value> = BTreeMap::new();
    for call in [execute, stored, &nested] {
        let mut accounts = AccountMap::default();

        for _ in 0..MAX_ROUNDS {
            match render_landed_call(call, &accounts, &[]).unwrap() {
                LandedCallStep::Done(_) => break,
                LandedCallStep::Fetch(addresses) => {
                    let fetched: Vec<Option<Account>> = addresses
                        .iter()
                        .map(|address| {
                            let held = svm.get_account(&solana(address))?;

                            Some(Account { owner: spec_address(&held.owner), data: held.data, lamports: held.lamports })
                        })
                        .collect();
                    for (address, account) in addresses.iter().zip(&fetched) {
                        let value = account.as_ref().map_or(Value::Null, |account| {
                            json!({
                                "owner": base58(&account.owner.0),
                                "lamports": account.lamports,
                                "data": base64(&account.data),
                            })
                        });
                        recorded.insert(base58(&address.0), value);
                    }

                    accounts.insert_fetched(&addresses, fetched);
                }
            }
        }
    }

    let write = |name: &str, value: &Value| {
        std::fs::write(format!("{FIXTURES}/{name}"), serde_json::to_string_pretty(value).unwrap() + "\n").unwrap();
    };
    write("vector-execute.json", &answer);
    write("vector-execute-accounts.json", &json!(recorded));
    println!("signature {}\nvoter {voter}\nmultisig {multisig}\nvault {vault}\nto {to}", meta.signature);
}
