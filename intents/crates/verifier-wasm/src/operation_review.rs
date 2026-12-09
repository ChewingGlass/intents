use sdp_intents_check_call::bunker::{self, BunkerCall, EpochNonce, MessageAge, Settings, BUNKER_PROGRAM};
use sdp_intents_message::WireMessage;
use sdp_intents_planner::{json::base58, Transaction};
use serde_json::{json, Value};

use crate::owner_review::{address, number, text, Review, ReviewState};
use crate::request_documents::error;
use crate::verification::Decoded;
use crate::Input;

/// An administrative transaction that the page signs: the `open` of a bunker, or a settings change.
/// An open's signers are the fee payer and the create key, which the page holds.
pub(crate) fn review(input: &Input, decoded: &Decoded, request: &Value) -> Result<Review, String> {
    let kind = text(request, "kind")?;
    let owner = address(request, "owner")?;
    let addresses = crate::owner_review::request_addresses(request, kind == "open")?;
    let fee_payer = address(request, "feePayer")?;
    let signers = match kind {
        "open" => vec![fee_payer, address(request, "createKey")?],
        _ => vec![fee_payer],
    };
    if decoded.wire.signers() != signers.as_slice() {
        return Err("the administrative transaction has another signer".to_owned());
    }

    let state = ReviewState { input, owner, addresses, cluster: text(request, "cluster")? };
    let lookup = bunker::wallet_lookup_address(&state.addresses.vault())?;
    let required = match kind {
        "settings" => vec![state.addresses.bunker(), crate::owner_review::clock()?],
        _ => vec![state.addresses.bunker(), lookup],
    };

    let missing = state.missing(required);
    if !missing.is_empty() {
        return Ok(Review::Fetch(missing));
    }

    let expected = match kind {
        "open" => open(&state, request, lookup, fee_payer)?,
        "settings" => signed_settings(&state, request, &fee_payer)?,
        _ => return Err("the administrative operation is unknown".to_owned()),
    };

    same_message(&decoded.wire, &expected)?;

    Ok(Review::Done(json!({ "signers": signers.iter().map(base58).collect::<Vec<_>>() })))
}

/// The `open` of the bunker of `createKey`, which the owner signed, for a bunker that is not open.
/// The request carries the owner's `ownerKind`, `signature` and `signedForm`.
fn open(
    state: &ReviewState<'_>,
    request: &Value,
    lookup: sdp_intents_spec::Address,
    fee_payer: sdp_intents_spec::Address,
) -> Result<Transaction, String> {
    if state.input.account(&lookup).flatten().is_some()
        || state.input.account(&state.addresses.bunker()).flatten().is_some()
    {
        return Err("the bunker is already open".to_owned());
    }

    let kind = u8::try_from(number(request, "ownerKind")?).ok().and_then(|kind| bunker::OwnerKind::try_from(kind).ok());
    let kind = kind.ok_or("the owner kind is unknown")?;
    let signature = bs58::decode(text(request, "signature")?).into_vec().map_err(error)?;
    let envelope = bunker::envelope_from_json(request.get("signedForm"))?;
    let form = bunker::SignedForm::parse(&envelope).map_err(error)?;
    let signature = bunker::TextSignature { signature: bunker::OwnerSignature::new(kind.get(), &signature), form };
    let signed = bunker::SignedOpen { kind, signature };
    let create_key = address(request, "createKey")?;

    bunker::open_transaction(fee_payer, &bunker::BunkerOpen { create_key, owner: state.owner, signed })
}

fn signed_settings(
    state: &ReviewState<'_>,
    request: &Value,
    fee_payer: &sdp_intents_spec::Address,
) -> Result<Transaction, String> {
    let account = state.owned(&state.addresses.bunker(), &BUNKER_PROGRAM)?;
    if bunker::bunker_owner(&account.data) != Some(state.owner) {
        return Err("the bunker belongs to another owner".to_owned());
    }

    let nonces = bunker::nonces(&account.data).ok_or("the bunker's nonces are invalid")?;
    let call = settings(state, request, nonces.epoch_nonce())?;
    let signature = bs58::decode(text(request, "signature")?).into_vec().map_err(error)?;
    let signature = bunker::OwnerSignature::new(state.owner_kind()?.get(), &signature);
    let envelope = bunker::envelope_from_json(request.get("signedForm"))?;
    let form = bunker::SignedForm::parse(&envelope).map_err(error)?;

    bunker::signed_transaction(&call, &bunker::TextSignature { signature, form }, fee_payer)
}

pub(crate) fn settings(state: &ReviewState<'_>, request: &Value, nonce: EpochNonce) -> Result<BunkerCall, String> {
    let window = state.window(number(request, "issuedAt")?, number(request, "expiresAt")?)?;
    let seconds = u32::try_from(number(request, "maxMessageAgeSeconds")?).map_err(error)?;
    let maximum = MessageAge::try_from(seconds).map_err(|_| "the message age is invalid")?;
    let owner_kind = state.owner_kind()?;

    let addresses = state.addresses;

    bunker::settings_call(&Settings {
        owner: &state.owner,
        addresses,
        owner_kind,
        nonce,
        cluster: state.cluster,
        window,
        maximum,
    })
}

fn same_message(actual: &WireMessage, transaction: &Transaction) -> Result<(), String> {
    let expected =
        WireMessage::compile(transaction, actual.solana().recent_blockhash().to_bytes().into(), actual.version(), &[])
            .map_err(error)?;
    if actual.bytes() != expected.bytes() {
        return Err("the transaction changes the requested administrative operation".to_owned());
    }

    Ok(())
}
