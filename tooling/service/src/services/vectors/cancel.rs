//! The cancel of a Vector wallet's unsent texts. A cancel moves the main nonce, which stops every
//! unsent text, or one lane's nonce. `submit` finishes it as it finishes an intent. A relayed cancel
//! pays the relay fee from the system wallet inside the signed text. The verifier admits it only
//! under an editable own scope with no guard while it runs, so the service checks that first. An
//! unpaid cancel has no such condition, and its fee payer signs and pays.

use std::time::Instant;

use serde::Deserialize;
use serde_json::{json, Value};

use intents_chain::Freshness;
use intents_check_call::relay_payer::RELAY_BUDGET;
use intents_check_call::vector::{
    pause_address, verifier_paused, SignatureSlot, VectorCall, VectorCancel, VectorLane, VectorPrograms, VectorWallet,
};
use intents_client::json::{base58, base64};
use intents_client::message::{MessageVersion, WireMessage};
use intents_planner::Account;
use intents_spec::registry::scope::{Scope, ScopeLock};
use intents_spec::registry::vector_identity::VectorScope;
use intents_spec::Address;

use crate::{Service, ServiceError};

use super::execution::{account, address, relay_quote, require_rent_funds, scope_account, scope_address, ScopeKind};
use super::refused;
use super::scheme::Scheme;
use super::slot::holds_inline_signature;
use super::state::Pending;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Cancel {
    wallet: String,
    /// A nonce account of the wallet. Without it, the cancel moves the main nonce.
    lane: Option<String>,
    /// The fee payer of an unpaid cancel. A relayed cancel has the relay's payer.
    payer: Option<String>,
    /// Pays the relay fee from the system wallet, so that the relay signs and pays the network fee.
    #[serde(default)]
    relay: bool,
}

pub(crate) async fn cancel(service: &Service, request: Cancel) -> Result<Value, ServiceError> {
    let vector = address(&request.wallet)?;
    let lane = request.lane.as_deref().map(address).transpose()?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let accounts = wallet_and_lane(service, vector, lane).await?;
    let [Some(account), lane_account @ ..] = accounts.as_slice() else {
        return Err(refused("the on-chain account does not exist"));
    };
    let wallet = VectorWallet::read(programs, vector, account.owner, &account.data).map_err(refused)?;
    let scheme =
        Scheme::of_verifier(&programs, &wallet.verifier).ok_or_else(|| refused("unsupported Vector verifier"))?;
    let lane = read_lane(programs, lane, lane_account, &vector)?;
    let relay = match request.relay {
        true => Some(relayed_cancel(service, &wallet, request.payer.as_deref()).await?),
        false => None,
    };
    let fee_payer = match (&relay, request.payer.as_deref()) {
        (Some(quote), _) => quote.payer,
        (None, Some(payer)) => address(payer)?,
        (None, None) => return Err(refused("an unpaid cancel needs a fee payer")),
    };
    let mut cancel = VectorCancel {
        core: programs.core,
        wallet,
        signature: SignatureSlot::Inline,
        cluster: service.cluster,
        lane,
        fee_payer,
        relay: relay.as_ref().map(|quote| quote.amount),
    };
    let mut call = VectorCall::cancel(&cancel).map_err(refused)?;
    if scheme == Scheme::MlDsa44 {
        let mut sized = call.transaction.clone();
        if relay.is_some() {
            sized.budget = RELAY_BUDGET;
        }

        if !holds_inline_signature(&sized, false)? {
            if relay.is_some() {
                return Err(refused("the cancel does not hold the ML-DSA-44 signature; send an unpaid cancel"));
            }

            cancel.signature = SignatureSlot::Buffer { writer: fee_payer };
            call = VectorCall::cancel(&cancel).map_err(refused)?;
        }
    }

    let unsigned =
        WireMessage::compile(&call.transaction, intents_client::Blockhash::default(), MessageVersion::V1, &[])?;
    let preview = base58(&intents_client::fresh_address());
    let answer = json!({
        "preview": preview,
        "text": call.text,
        "message": base64(unsigned.bytes()),
        "scheme": scheme,
        "signer": scheme.key_text(&call.key),
        "wallet": base58(&vector),
        "systemWallet": base58(&wallet.addresses.system),
        "lane": call.lane.as_ref().map(base58),
    });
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

/// The relay's quote, when the wallet's scope and verifier admit a relayed cancel. The refusal names
/// the unpaid cancel, which has no such condition.
async fn relayed_cancel(
    service: &Service,
    wallet: &VectorWallet<'_>,
    requested_payer: Option<&str>,
) -> Result<super::execution::RelayQuote, ServiceError> {
    let quote = relay_quote(service)?;
    if let Some(payer) = requested_payer {
        if address(payer)? != quote.payer {
            return Err(refused("a relayed cancel has the relay's fee payer"));
        }
    }

    let unpaid = |reason: &str| refused(format!("{reason}; send an unpaid cancel"));
    if !matches!(wallet.tail.scope, VectorScope::Own) {
        return Err(unpaid("a relayed cancel needs the wallet's own scope"));
    }

    let system = wallet.addresses.system;
    let scope = scope_account(service, &scope_address(&wallet.tail.scope, &system)?, ScopeKind::Own).await?;
    let scope = Scope::parse(&scope.data).map_err(|error| refused(error.to_string()))?;
    let guarded = !scope.header.guards().map_err(|error| refused(error.to_string()))?.is_empty();
    if guarded || !matches!(scope.header.lock(), Ok(ScopeLock::Editable)) {
        return Err(unpaid("a relayed cancel needs an editable scope with no guard"));
    }

    let pause = account(service, &pause_address(&wallet.verifier).map_err(refused)?).await?;
    if verifier_paused(&pause.data) != Some(false) {
        return Err(unpaid("the verifier is paused"));
    }

    require_rent_funds(service, &system, 0, Some(quote.amount)).await?;

    Ok(quote)
}
