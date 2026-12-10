use base64::Engine as _;
use sdp_intents_bunker_text::{bunker_message_suffix, BunkerNonces, BunkerRent, Lane, LaneNonce, RelayFee};
use sdp_intents_bunker_wire::{Invocation, VersionIds};
use sdp_intents_check_call::bunker::{
    compact_payload, owner_key_account, unsigned_signature_placement, OwnerKind, RelayedCall, RelayedSignature,
    SignaturePlacement, TextSignature,
};
use sdp_intents_compiler::Catalog;
use sdp_intents_engine::{Payers, Recipe};
use sdp_intents_message::WireMessage;
use sdp_intents_planner::{
    json::base58, render_review_call, AccountMap, Instruction, LandedCall, LandedCallStep, MovementDirection,
    Transaction,
};
use sdp_intents_registry_client::{instruction_discriminator, labels_address};
use sdp_intents_spec::{Address, Intent, Interface, REGISTRY_PROGRAM};
use serde_json::{json, Value};
use std::num::NonZeroU64;

use crate::amounts::{base_unit_request, AmountReview};
use crate::owner_review::{address, number, text, Review, ReviewState};
use crate::relay::{bunker_call, check_wire, commitment};
use crate::request_documents::{error, match_compiled, nested_request, Documents, VersionAddresses};

pub(crate) fn review(state: &ReviewState<'_>, request: &Value, nonces: &BunkerNonces) -> Result<Review, String> {
    let message = base64::engine::general_purpose::STANDARD.decode(text(request, "message")?).map_err(error)?;
    let wire = WireMessage::parse(&message).map_err(error)?;
    let transaction = wire.decode(&[]).map_err(error)?;
    check_wire(&wire, &transaction)?;
    let relay = bunker_call(&transaction)?;
    if relay.bunker != state.addresses.bunker()
        || relay.vault != state.addresses.vault()
        || relay.open.is_some()
        || relay.signature != RelayedSignature::Args(TextSignature::unsigned().signature.to_buf())
        || transaction.fee_payer != address(request, "feePayer")?
    {
        return Err("the unsigned relay has another vault, fee payer, or instruction shape".to_owned());
    }

    let execute = execute(&transaction)?;
    let verified = Draft::decode(execute, state, request, nonces)?;
    let missing = state.missing(verified.versions.all());
    if !missing.is_empty() {
        return Ok(Review::Fetch(missing));
    }

    let documents = verified.versions.documents(state.input)?;
    let check = verified.expand(&documents)?;
    let call = LandedCall::from_check(&check, &verified.accounts).map_err(error)?;
    let expected = request.get("intent").ok_or("the review has no requested intent")?;
    let intent = Intent::parse(call.intent()).map_err(error)?;
    let interface = Interface::parse(documents.interface).map_err(error)?;
    let nested = nested_request(&interface, &intent, expected)?;
    if let Some(nested) = &nested {
        let missing = state.missing(nested.versions.all());
        if !missing.is_empty() {
            return Ok(Review::Fetch(missing));
        }
    }

    let catalog = documents.bind_request(Catalog::default(), &intent, expected)?;
    let catalog = match nested {
        Some(nested) => {
            nested.versions.documents(state.input)?.bind_request(catalog, &nested.intent, nested.expected)?
        }
        None => catalog,
    };
    let vault = state.addresses.vault();
    let payers = Payers { fee: &transaction.fee_payer, rent: &vault };
    let expected = match base_unit_request(state.input, &catalog, expected, payers)? {
        AmountReview::Fetch(addresses) => return Ok(Review::Fetch(addresses)),
        AmountReview::Request(expected) => expected,
    };

    match_compiled(&catalog, expected, call.intent())?;
    let co_signers = new_signers(&documents, &call, payers)?;
    let missing = state.missing(co_signers.iter().copied());
    if !missing.is_empty() {
        return Ok(Review::Fetch(missing));
    }

    let actual = transaction.signers();
    if actual.len() != co_signers.len().saturating_add(1)
        || co_signers.iter().any(|address| {
            !actual.contains(address)
                || state
                    .input
                    .account(address)
                    .flatten()
                    .is_some_and(|account| account.lamports != 0 || !account.data.is_empty())
        })
    {
        return Err("only new signer inputs of the requested intent may co-sign".to_owned());
    }

    let reviewed = Execution { call: &call, transaction: &transaction, relay: &relay, co_signers };
    verified.review(state, request, &reviewed)
}

fn execute(transaction: &Transaction) -> Result<&Instruction, String> {
    transaction
        .instructions
        .iter()
        .rev()
        .find(|instruction| !instruction.is_budget())
        .ok_or_else(|| "the relay has no execute".to_owned())
}

fn new_signers(documents: &Documents<'_>, call: &LandedCall<'_>, payers: Payers<'_>) -> Result<Vec<Address>, String> {
    let recipe = Recipe::parse(documents.interface, documents.implementation, call.intent(), payers).map_err(error)?;

    let signers = recipe.present_signer_inputs().map_err(error)?;

    signers
        .filter_map(|signer| match signer {
            Ok(address) if address == *payers.rent => None,
            result => Some(result.map_err(error)),
        })
        .collect()
}

struct Execution<'a> {
    call: &'a LandedCall<'a>,
    transaction: &'a Transaction,
    relay: &'a RelayedCall,
    co_signers: Vec<Address>,
}

struct Draft {
    accounts: Vec<Address>,
    versions: VersionAddresses,
    invocation: Invocation,
    issued_at: u64,
    nonce: LaneNonce,
}

impl Draft {
    fn decode(
        execute: &Instruction,
        state: &ReviewState<'_>,
        request: &Value,
        nonces: &BunkerNonces,
    ) -> Result<Self, String> {
        let accounts: Vec<Address> = execute.accounts.iter().map(|account| account.address).collect();
        let [_, _, registry, owner_key, ..] = accounts.as_slice() else {
            return Err("the execute has too few accounts".to_owned());
        };

        if *registry != REGISTRY_PROGRAM {
            return Err("the execute uses another registry".to_owned());
        }

        if *owner_key != owner_key_account(state.owner_kind()?, &state.owner)?.address {
            return Err("the execute names another owner key account".to_owned());
        }

        let compact = compact_payload(&execute.data, &accounts)?.ok_or("the execute has no compact invocation")?;
        let [_, rent, _, _, interface, implementation, ..] = compact.accounts else {
            return Err("the execute has too few registry check accounts".to_owned());
        };

        if *rent != state.addresses.vault() {
            return Err("the execute names another rent payer".to_owned());
        }

        let (issued_at, rest) =
            compact.authorization.split_first_chunk::<8>().ok_or("the execute has no issue time")?;
        let ([lane], rest) = rest.split_first_chunk::<1>().ok_or("the execute has no lane")?;
        let (nonce, owner_signed) = rest.split_first_chunk::<32>().ok_or("the execute has no nonce")?;
        let lane = Lane::try_from(*lane).map_err(|_| "the execute names a lane outside 0 to 7")?;
        let current = nonces.lane_nonce(lane);
        let unsigned = TextSignature::unsigned().execute_tail()?;
        if u64::from(lane.get()) != number(request, "lane")? || *nonce != current.value || owner_signed != unsigned {
            return Err("the execute names a different or stale lane".to_owned());
        }

        Ok(Self {
            accounts: compact.accounts.to_vec(),
            versions: VersionAddresses { interface: *interface, implementation: *implementation },
            invocation: Invocation::decode(compact.invocation, compact.accounts).map_err(error)?,
            issued_at: u64::from_le_bytes(*issued_at),
            nonce: current,
        })
    }

    fn expand(&self, documents: &Documents<'_>) -> Result<Vec<u8>, String> {
        let ids = VersionIds {
            interface: document_id(documents.interface)?,
            implementation: document_id(documents.implementation)?,
        };

        self.invocation.expand(ids, &instruction_discriminator("begin_inner_intent")).map_err(error)
    }

    fn review(&self, state: &ReviewState<'_>, request: &Value, execution: &Execution<'_>) -> Result<Review, String> {
        let Execution { call, transaction, relay, co_signers } = execution;
        let book = labels_address(&state.addresses.vault(), "").map_err(error)?;
        if call.book().is_some_and(|used| used != book) {
            return Err("the execute uses another vault's label book".to_owned());
        }

        let window = state.window(self.issued_at, call.expires_at())?;
        let fee = relay_fee(request, relay, relayed_signatures(transaction, state.owner_kind()?)?)?;
        let mut accounts = AccountMap::default();
        for (address, account) in &state.input.accounts {
            accounts.insert_fetched(&[*address], vec![account.clone()]);
        }

        let vault = state.addresses.vault();
        match render_review_call(call, &accounts, vault).map_err(error)? {
            LandedCallStep::Fetch(addresses) => Ok(Review::Fetch(state.missing(addresses))),
            LandedCallStep::Done(rendered) => {
                let vault_label = call.hinted_label(&accounts, &vault);
                let rent = BunkerRent {
                    max_lamports: call.check_rent_cap(),
                    vault: &vault,
                    vault_label: vault_label.as_deref(),
                };
                let suffix = bunker_message_suffix(
                    state.cluster,
                    state.addresses.vault_index(),
                    &self.nonce,
                    window,
                    Some(&rent),
                    fee.as_ref(),
                );

                Ok(Review::Done(json!({
                    "text": format!("{}{suffix}", rendered.text),
                    "nonce": self.nonce.text(),
                    "display": rendered.display,
                    "guarantees": rendered.guarantees,
                    "keptOutputs": rendered.kept_outputs.iter().map(|entry| json!({
                        "name": entry.name, "kind": entry.kind, "value": entry.value,
                    })).collect::<Vec<_>>(),
                    "commitment": commitment(transaction)?,
                    "coSigners": co_signers.iter().map(base58).collect::<Vec<_>>(),
                    "movements": rendered.movements.iter().map(|movement| json!({
                        "direction": match movement.direction {
                            MovementDirection::Gives => "gives",
                            MovementDirection::Gets => "gets",
                        },
                        "condition": movement.condition,
                        "mint": base58(&movement.mint),
                        "mintReference": movement.mint_reference,
                        "amount": movement.amount.to_string(),
                        "decimals": movement.decimals,
                    })).collect::<Vec<_>>(),
                })))
            }
        }
    }
}

fn document_id(document: &[u8]) -> Result<&[u8; 70], String> {
    sdp_intents_bunker_wire::document_id(document).map_err(|_| "the version has no document ID".to_owned())
}

/// The signatures that the relay pays the network for: the execute's signers, and the signature
/// buffer's write when the owner's signature does not fit the execute.
fn relayed_signatures(transaction: &Transaction, kind: OwnerKind) -> Result<usize, String> {
    let buffer_writes = match unsigned_signature_placement(transaction, kind)? {
        SignaturePlacement::Args => 0,
        SignaturePlacement::Buffer => 1,
    };

    transaction.signers().len().checked_add(buffer_writes).ok_or_else(|| "too many signatures".to_owned())
}

fn relay_fee(request: &Value, relay: &RelayedCall, signers: usize) -> Result<Option<RelayFee>, String> {
    let fee = request.get("relay").ok_or("the request has no relay fee quote")?;
    let payment = match (fee.is_null(), relay.payment) {
        (true, None) => return Ok(None),
        (false, Some(payment)) => payment,
        (true, Some(_)) | (false, None) => return Err("the execute changes the quoted relay fee".to_owned()),
    };
    let per_signature = text(fee, "amount")?.parse::<u64>().map_err(error)?;
    let total = u64::try_from(signers).ok().and_then(|signers| signers.checked_mul(per_signature));
    if total != Some(payment.amount)
        || payment.mint != address(fee, "mint")?
        || payment.recipient != address(fee, "recipient")?
    {
        return Err("the execute changes the quoted relay fee".to_owned());
    }

    let amount = NonZeroU64::new(payment.amount).ok_or("the relay fee is zero")?;

    Ok(Some(RelayFee { amount, mint: payment.mint, recipient: payment.recipient }))
}
