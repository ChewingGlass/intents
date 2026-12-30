//! `GET /v1/wallets/{address}/history`: the wallet's landed transactions, newest first, with the
//! text that the owner signed for each intent. A transaction carries its intents in the steps of
//! its registry `execute`: a top-level one, or one that a program makes by CPI, such as a Vector
//! `Passthrough`, which RPC lists among the inner instructions. A Vector direct op carries its one
//! step in the `check_direct_v1` that its `Verify` makes. The registry keeps every published
//! version, so each intent renders from the exact documents that it names. An `execute` that
//! a Squads execution runs is one of those calls. A transaction with no step is `other`.
//!
//! A page costs one `getSignaturesForAddress`, one `getTransaction` for each signature that the
//! service has not read, at most `READS_AT_ONCE` at a time, and at most
//! `render::MAX_RENDER_ROUNDS` reads of accounts through the cache. A landed transaction never
//! changes, so the service keeps each entry that rendered whole, and reads it once.

mod landed;
mod render;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Mutex;

use futures_util::{stream, StreamExt as _};
use serde::Deserialize;
use serde_json::{json, Value};
use solana_signature::Signature;

use intents_chain::SignedEntry;
use intents_check_call::vector::VectorPrograms;
use intents_planner::{DirectSigners, LandedCall, Name, Reviewer};
use intents_registry_client::find_program_address;

use intents_spec::invocation::direct_args::CheckDirectView;
use intents_spec::Address;

use crate::{Service, ServiceError};
use landed::{LandedRead, ProgramCall};
use render::IntentCall;

pub const MAX_PAGE: usize = 25;
const DEFAULT_PAGE: usize = 10;
const READS_AT_ONCE: usize = 4;
/// The entries that the service keeps. It forgets them all when it holds more.
const MAX_KEPT: usize = 4096;

/// The rendered entries, by wallet and signature. An entry names the wallet's change of lamports,
/// so another wallet that the same transaction names has its own entry.
#[derive(Default)]
pub struct LandedHistory {
    kept: Mutex<HashMap<HistoryKey, Value>>,
}

/// The lists name addresses in an entry's displays, so an entry keeps the lists that it rendered with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HistoryKey {
    wallet: Address,
    signature: Signature,
    lists: Vec<String>,
}

impl LandedHistory {
    fn get(&self, key: &HistoryKey) -> Option<Value> {
        self.kept.lock().ok()?.get(key).cloned()
    }

    fn keep(&self, key: HistoryKey, entry: &Value) {
        let Ok(mut kept) = self.kept.lock() else { return };

        if kept.len() >= MAX_KEPT {
            kept.clear();
        }

        kept.insert(key, entry.clone());
    }
}

/// `?before=<signature>&limit=<n>&lists=<list>,<list>`, with `limit` at most [`MAX_PAGE`]. Each list,
/// such as `solana.org/assets`, names addresses in the displays, and in no signed text.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PageQuery {
    before: Option<String>,
    limit: Option<usize>,
    lists: Option<String>,
}

struct Page {
    before: Option<Signature>,
    limit: usize,
    lists: Vec<String>,
}

impl TryFrom<PageQuery> for Page {
    type Error = ServiceError;

    fn try_from(query: PageQuery) -> Result<Self, ServiceError> {
        let before = query.before.map(|text| text.parse()).transpose();
        let limit = query.limit.unwrap_or(DEFAULT_PAGE);
        let lists = query.lists.unwrap_or_default();

        Ok(Self {
            before: before.map_err(|_| ServiceError::invalid_request("`before` is a signature"))?,
            limit: (1..=MAX_PAGE)
                .contains(&limit)
                .then_some(limit)
                .ok_or_else(|| ServiceError::invalid_request(format!("`limit` is from 1 to {MAX_PAGE}")))?,
            lists: lists.split(',').filter(|list| !list.is_empty()).map(str::to_owned).collect(),
        })
    }
}

/// `{ transactions, next }`. `next` is the `before` of the following page, when this page is full.
pub(crate) async fn history(service: &Service, wallet: Address, query: PageQuery) -> Result<Value, ServiceError> {
    let page = Page::try_from(query)?;
    let signed = service.chain.recent_signatures(&wallet, page.before.as_ref(), page.limit).await?;
    let key = |entry: &SignedEntry| HistoryKey { wallet, signature: entry.signature, lists: page.lists.clone() };

    let unread: Vec<&SignedEntry> = signed.iter().filter(|entry| service.history.get(&key(entry)).is_none()).collect();
    let display_names = crate::labels::display_names(service, &page.lists).await?;
    let read = read_entries(service, &wallet, &unread, &display_names).await?;

    read.iter().filter(|read| complete(&read.json)).for_each(|read| service.history.keep(key(read.signed), &read.json));

    let transactions: Vec<Value> = signed
        .iter()
        .filter_map(|entry| {
            let fresh = read.iter().find(|read| read.signed.signature == entry.signature);

            fresh.map(|read| read.json.clone()).or_else(|| service.history.get(&key(entry)))
        })
        .collect();
    let next = (signed.len() == page.limit).then(|| signed.last().map(|entry| entry.signature.to_string())).flatten();

    Ok(json!({ "transactions": transactions, "next": next }))
}

/// A transaction that this request read, and its entry.
struct ReadEntry<'e> {
    signed: &'e SignedEntry,
    json: Value,
}

/// A transaction that RPC answered.
struct Held<'e> {
    signed: &'e SignedEntry,
    answer: Value,
}

/// The entry of each signature that RPC still holds, rendered.
async fn read_entries<'e>(
    service: &Service,
    wallet: &Address,
    unread: &[&'e SignedEntry],
    display_names: &[Name],
) -> Result<Vec<ReadEntry<'e>>, ServiceError> {
    let held = held_transactions(service, unread).await?;
    let landed: Vec<Landed<'_>> =
        held.iter().map(|held| Landed { signed: held.signed, read: LandedRead::read(&held.answer, wallet) }).collect();

    let programs = VectorPrograms::for_cluster(service.cluster);
    let calls: Vec<Vec<Result<IntentCall<'_>, String>>> =
        landed.iter().map(|landed| landed.intent_calls(&programs, wallet)).collect();
    let page_calls = render::page_calls(&calls);
    let held = held_accounts(wallet, &programs);
    let reviewer = Reviewer::of(&held);
    let mut rendered = render::render_page(&service.chain, &page_calls, display_names, reviewer).await?.into_iter();

    Ok(landed
        .iter()
        .zip(&calls)
        .map(|(landed, calls)| {
            let intents: Vec<Value> = calls
                .iter()
                .map(|call| match call {
                    Ok(_) => rendered.next().unwrap_or(Value::Null),
                    Err(reason) => json!({ "decodeError": reason }),
                })
                .collect();

            ReadEntry { signed: landed.signed, json: entry_json(landed.signed, &landed.read, intents) }
        })
        .collect())
}

/// The transaction of each signature that RPC still holds, at most [`READS_AT_ONCE`] reads at a time.
async fn held_transactions<'e>(service: &Service, unread: &[&'e SignedEntry]) -> Result<Vec<Held<'e>>, ServiceError> {
    let chain = &service.chain;
    let signatures: Vec<String> = unread.iter().map(|entry| entry.signature.to_string()).collect();
    let answers: Vec<_> = stream::iter(signatures)
        .map(|signature| async move { chain.landed_with_meta(&signature).await })
        .buffered(READS_AT_ONCE)
        .collect()
        .await;

    Ok(unread
        .iter()
        .zip(answers)
        .filter_map(|(signed, answer)| answer.transpose().map(|answer| answer.map(|answer| Held { signed, answer })))
        .collect::<Result<Vec<_>, _>>()?)
}

/// A transaction that RPC answered, and what the service read of it.
struct Landed<'e> {
    signed: &'e SignedEntry,
    read: Result<LandedRead, String>,
}

impl Landed<'_> {
    fn registry_calls(&self) -> &[landed::RegistryCall] {
        self.read.as_ref().map(|read| read.calls.as_slice()).unwrap_or_default()
    }

    /// Each registry call that holds an intent, or why one does not decode. A call is
    /// `by_verifier` when `wallet`'s text verifier ran it ([`signed_by_wallet`]).
    fn intent_calls(&self, programs: &VectorPrograms, wallet: &Address) -> Vec<Result<IntentCall<'_>, String>> {
        let landed = self.signed.error.is_none();
        let calls = self.registry_calls();

        calls
            .iter()
            .zip(signed_by_wallet(calls, programs, wallet))
            .flat_map(|(call, signed)| match landed_steps(call) {
                Ok(steps) => steps.into_iter().map(|step| Ok(intent_call(step, landed && signed))).collect(),
                Err(error) => vec![Err(error)],
            })
            .collect()
    }
}

/// The steps of an `execute`, or the one step of a direct op's `check_direct_v1`, whose accounts
/// are the tail of its `Verify`.
fn landed_steps(call: &landed::RegistryCall) -> Result<Vec<LandedCall<'_>>, String> {
    let Some(direct) = CheckDirectView::parse(&call.data) else {
        return LandedCall::parse(&call.data, &call.accounts).map_err(|error| error.to_string());
    };

    let CheckDirectView { principal, authority, args } = direct.map_err(|error| error.to_string())?;
    let signers = DirectSigners { principal, authority };
    let step = LandedCall::direct(args.step, args.expires_at, signers, &call.accounts, args.book);

    step.map(|step| vec![step]).map_err(|error| error.to_string())
}

/// A step that a text verifier covered states its rent in the text's own `Rent:` line, so its part
/// has none.
fn intent_call(step: LandedCall<'_>, by_verifier: bool) -> IntentCall<'_> {
    let call = match by_verifier {
        true => step.without_rent(),
        false => step,
    };

    IntentCall { call, by_verifier }
}

/// The first byte of a text verifier's `Verify` data.
const VERIFY_TAG: u8 = 0;

/// What a registry call's top-level instruction is, for the signature that covers the call.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cover {
    /// The `Verify` of a text verifier, for this wallet.
    OwnVerify,
    /// The `Verify` of a text verifier, for another wallet.
    OtherVerify,
    /// A Vector `Passthrough`, which the `Verify` before it covers.
    Passthrough,
    Uncovered,
}

/// The `Verify` account that names the Vector wallet. A verifier checks the wallet's signature over
/// the text of the intents that it passes to the registry, and the transaction fails when the check fails.
fn cover(call: &ProgramCall, programs: &VectorPrograms, wallet: &Address) -> Cover {
    if call.program == programs.core {
        return Cover::Passthrough;
    }

    if ![programs.ed25519, programs.mldsa44].contains(&call.program) {
        return Cover::Uncovered;
    }

    match call.data.first() {
        Some(&VERIFY_TAG) if call.accounts.first().is_some_and(|vector| is_wallet(vector, wallet, programs)) => {
            Cover::OwnVerify
        }
        Some(&VERIFY_TAG) => Cover::OtherVerify,
        Some(_) | None => Cover::Uncovered,
    }
}

/// The accounts of the history's wallet: `wallet`, and the system address that the Vector program
/// derives from it when it is a Vector account.
fn held_accounts(wallet: &Address, programs: &VectorPrograms) -> Vec<Address> {
    let system = find_program_address(&[&wallet.0], &programs.core).ok();

    [*wallet].into_iter().chain(system).collect()
}

/// Whether `wallet` is the Vector account or its system address, which the Vector program derives
/// from the account.
fn is_wallet(vector: &Address, wallet: &Address, programs: &VectorPrograms) -> bool {
    vector == wallet || find_program_address(&[&vector.0], &programs.core).is_ok_and(|system| &system == wallet)
}

/// For each registry call, whether the signature of `wallet` covers its text. The `execute` of a
/// `Passthrough` takes the result of the last `Verify` before it, whose check rendered its text. A
/// direct op's `Verify` rendered the op, so an `execute` that the op runs has no signed text.
fn signed_by_wallet(calls: &[landed::RegistryCall], programs: &VectorPrograms, wallet: &Address) -> Vec<bool> {
    let mut execute_signed = false;

    calls
        .iter()
        .map(|call| match call.parent.as_ref().map_or(Cover::Uncovered, |parent| cover(parent, programs, wallet)) {
            Cover::OwnVerify => {
                execute_signed = CheckDirectView::parse(&call.data).is_none();
                true
            }
            Cover::OtherVerify => {
                execute_signed = false;
                false
            }
            Cover::Passthrough => execute_signed,
            Cover::Uncovered => false,
        })
        .collect()
}

/// A transaction that the service cannot read shows as `other`, with `readError`.
fn entry_json(entry: &SignedEntry, read: &Result<LandedRead, String>, intents: Vec<Value>) -> Value {
    let lamports_change = read.as_ref().ok().and_then(|read| read.lamports_change);
    let mut json = json!({
        "signature": entry.signature.to_string(),
        "slot": entry.slot.to_string(),
        "blockTime": entry.block_time,
        "status": if entry.error.is_some() { "failed" } else { "succeeded" },
        "lamportsChange": lamports_change.map(|change| change.to_string()),
    });
    let Some(fields) = json.as_object_mut() else { return json };

    if let Some(error) = &entry.error {
        fields.insert("error".to_owned(), Value::from(failure_reason(error)));
    }

    if let Err(reason) = read {
        fields.insert("readError".to_owned(), Value::from(reason.as_str()));
    }

    match intents.is_empty() {
        true => fields.insert("kind".to_owned(), Value::from("other")),
        false => {
            fields.insert("intents".to_owned(), Value::from(intents));
            fields.insert("kind".to_owned(), Value::from("intents"))
        }
    };

    json
}

/// An entry is complete when the service read it and rendered every intent. Another read can
/// render one that did not.
fn complete(entry: &Value) -> bool {
    let intents = entry.get("intents").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();

    entry.get("readError").is_none() && intents.iter().all(|intent| intent.get("message").is_some())
}

/// A short reason for RPC's error of a failed transaction, such as `instruction 1: custom error 6001`.
fn failure_reason(error: &Value) -> String {
    let Some([position, reason]) = error.get("InstructionError").and_then(Value::as_array).map(Vec::as_slice) else {
        return error.as_str().map_or_else(|| error.to_string(), str::to_owned);
    };
    let number = position.as_u64().map_or(0, |position| position.saturating_add(1));
    let reason = match reason.get("Custom").and_then(Value::as_u64) {
        Some(code) => format!("custom error {code}"),
        None => reason.as_str().map_or_else(|| reason.to_string(), str::to_owned),
    };

    format!("instruction {number}: {reason}")
}
