//! The cancel of a Vector wallet's unsent texts. A cancel moves the main nonce, which stops every
//! unsent text, or one lane's nonce. `submit` finishes it as it finishes an intent. A relayed cancel
//! pays the relay fee from the system wallet through an `execute` with no step, which the registry
//! checks and the scope's guards count. The verifier admits it only while it runs. An unpaid cancel
//! has no such condition, and its fee payer signs and pays.

use std::time::Instant;

use serde::{Deserialize, Serialize};

use intents_chain::Freshness;
use intents_check_call::relay_payer::RELAY_BUDGET;
use intents_check_call::vector::{
    pause_address, verifier_paused, CancelPayment, SignatureSlot, VectorLane, VectorPrograms, VectorTerms,
    VectorTransaction, VectorWallet, CLOCK_SKEW_SECONDS,
};
use intents_client::json::{base58, base64};
use intents_client::message::{MessageVersion, WireMessage};
use intents_planner::{fee_only_execute, Account, AccountMap, Budget, FeeOnlyWindow, Instruction};
use intents_spec::Address;

use crate::requests::wire::WireAddress;
use crate::{ErrorCode, Service, ServiceError};

use super::chain_reads::{account, chain_unix_time, not_open, require_rent_funds};
use super::create::own_scope;
use super::refused;
use super::relay::relay_quote;
use super::scheme::Scheme;
use super::scope_policy::scope_policy;
use super::slot::holds_inline_signature;
use super::state::Pending;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Cancel {
    wallet: WireAddress,
    /// A nonce account of the wallet. Without it, the cancel moves the main nonce.
    lane: Option<WireAddress>,
    /// The fee payer of an unpaid cancel. A relayed cancel has the relay's payer.
    payer: Option<WireAddress>,
    /// Pays the relay fee from the system wallet, so that the relay signs and pays the network fee.
    #[serde(default)]
    relay: bool,
}

/// The text is `cancel every unsent text`, with ` in lane <lane>` for a lane, then a relay line for a
/// relayed cancel, then the network and nonce lines. `message` is the unsigned v1 transaction.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreparedCancel {
    preview: String,
    text: String,
    message: String,
    scheme: Scheme,
    signer: String,
    wallet: String,
    system_wallet: String,
    lane: Option<String>,
}

pub(crate) async fn cancel(service: &Service, request: Cancel) -> Result<PreparedCancel, ServiceError> {
    let WireAddress(vector) = request.wallet;
    let lane = request.lane.map(|WireAddress(lane)| lane);
    let payer = request.payer.map(|WireAddress(payer)| payer);
    let programs = VectorPrograms::for_cluster(service.cluster);
    let accounts = wallet_and_lane(service, vector, lane).await?;
    let [Some(account), lane_account @ ..] = accounts.as_slice() else {
        return Err(not_open());
    };
    let wallet = VectorWallet::read(programs, vector, account.owner, &account.data).map_err(refused)?;
    let scheme =
        Scheme::of_verifier(&programs, &wallet.verifier).ok_or_else(|| refused("unsupported Vector verifier"))?;
    let lane = read_lane(programs, lane, lane_account, &vector)?;
    let relay = match request.relay {
        true => Some(relayed_cancel(service, &wallet, payer).await?),
        false => None,
    };
    let fee_payer = match (&relay, payer) {
        (Some(relay), _) => relay.payer,
        (None, Some(payer)) => payer,
        (None, None) => return Err(refused("an unpaid cancel needs a fee payer")),
    };
    let payment = match &relay {
        Some(relay) => CancelPayment::Relayed(&relay.execute),
        None => CancelPayment::FeePayer(fee_payer),
    };
    let mut terms = VectorTerms {
        cluster: service.cluster,
        signature: SignatureSlot::Inline,
        issued_at: relay.as_ref().map_or(0, |relay| relay.issued_at),
        now: relay.as_ref().map_or(0, |relay| relay.issued_at),
        maximum_age: intents_check_call::vector::MessageAge::DEFAULT,
        relay_fee: relay.as_ref().map(|relay| relay.fee),
        lane,
    };
    let mut call = VectorTransaction::cancel(&wallet, &terms, payment)?;
    if scheme == Scheme::MlDsa44 {
        let mut sized = call.transaction.clone();
        if relay.is_some() {
            sized.budget = Budget { heap_size: sized.budget.heap_size, ..RELAY_BUDGET };
        }

        if !holds_inline_signature(&sized, false)? {
            if relay.is_some() {
                return Err(unpaid("the cancel does not hold the ML-DSA-44 signature"));
            }

            terms.signature = SignatureSlot::Buffer { writer: fee_payer };
            call = VectorTransaction::cancel(&wallet, &terms, payment)?;
        }
    }

    let unsigned =
        WireMessage::compile(&call.transaction, intents_client::Blockhash::default(), MessageVersion::V1, &[])?;
    let preview = base58(&intents_client::fresh_address());
    let answer = PreparedCancel {
        preview: preview.clone(),
        text: call.text.signed.clone(),
        message: base64(unsigned.bytes()),
        scheme,
        signer: scheme.key_text(&call.key),
        wallet: base58(&vector),
        system_wallet: base58(&wallet.addresses.system),
        lane: call.lane.as_ref().map(base58),
    };
    let pending = Pending {
        call,
        relay: relay.is_some(),
        verifier: wallet.verifier,
        vector,
        migration: None,
        preamble: Vec::new(),
        saved: Instant::now(),
        tables: Vec::new(),
    };
    service.vector_wallets.save(preview, pending)?;

    Ok(answer)
}

/// The wallet account, then the lane account when there is one, in one read.
pub(super) async fn wallet_and_lane(
    service: &Service,
    vector: Address,
    lane: Option<Address>,
) -> Result<Vec<Option<Account>>, ServiceError> {
    let addresses: Vec<Address> = [vector].into_iter().chain(lane).collect();

    Ok(service.chain.accounts(&addresses, Freshness::Uncached).await?)
}

pub(super) fn read_lane(
    programs: VectorPrograms,
    lane: Option<Address>,
    accounts: &[Option<Account>],
    vector: &Address,
) -> Result<Option<VectorLane>, ServiceError> {
    match (lane, accounts) {
        (None, []) => Ok(None),
        (Some(address), [Some(account)]) => {
            VectorLane::read(programs, address, account.owner, &account.data, vector).map(Some).map_err(refused)
        }
        _ => Err(refused("the nonce account does not exist")),
    }
}

/// The relay's quote and the `execute` that pays it.
struct RelayedCancel {
    payer: Address,
    fee: core::num::NonZeroU64,
    issued_at: u64,
    execute: Instruction,
}

/// The relay's quote and its `execute`, when the verifier admits a relayed cancel. The refusal names
/// the unpaid cancel, which has no such condition.
async fn relayed_cancel(
    service: &Service,
    wallet: &VectorWallet<'_>,
    requested_payer: Option<Address>,
) -> Result<RelayedCancel, ServiceError> {
    let quote = relay_quote(service)?;
    let fee = quote.per_signature.fee(0)?;
    if requested_payer.is_some_and(|payer| payer != quote.payer) {
        return Err(refused("a relayed cancel has the relay's fee payer"));
    }

    let pause = account(service, &pause_address(&wallet.verifier).map_err(refused)?).await?;
    let now = chain_unix_time(service).await?;
    if verifier_paused(&pause.data, now) != Some(false) {
        return Err(unpaid("the verifier is paused"));
    }

    let system = wallet.addresses.system;
    require_rent_funds(service, &system, 0, Some(fee)).await?;

    let own = own_scope(&system)?;
    let policy = scope_policy(service, own, system).await?;
    let scopes: Vec<Address> = [own].into_iter().chain((policy.governing != own).then_some(policy.governing)).collect();
    let mut chain = AccountMap::default();
    chain.insert_fetched(&scopes, service.chain.accounts(&scopes, Freshness::Uncached).await?);
    let issued_at = now.saturating_sub(CLOCK_SKEW_SECONDS);
    let expires_at = issued_at.saturating_add(u64::from(policy.maximum_age.seconds()));
    let window = FeeOnlyWindow { issued_at, expires_at };
    let execute = fee_only_execute(&quote.payer, &system, fee, window, &chain);
    let execute = execute.map_err(|error| refused(error.to_string()))?;

    Ok(RelayedCancel { payer: quote.payer, fee, issued_at, execute })
}

/// A refusal of a relayed cancel. The unpaid cancel has no such condition.
fn unpaid(reason: &str) -> ServiceError {
    ServiceError::refused(ErrorCode::CancelUnpaid, format!("{reason}; send an unpaid cancel"))
}
