//! The cancel of a Vector wallet's unsent texts. A cancel moves the main nonce, which stops every
//! unsent text, or one lane's nonce. `submit` finishes it as it finishes an intent. The payer signs
//! and pays, because the relay takes its fee only from a transfer inside a `Passthrough`.

use std::time::Instant;

use serde::Deserialize;
use serde_json::{json, Value};

use intents_chain::Freshness;
use intents_check_call::vector::{VectorCall, VectorCancel, VectorLane, VectorPrograms, VectorWallet};
use intents_client::json::{base58, base64};
use intents_client::message::{MessageVersion, WireMessage};
use intents_planner::Account;
use intents_spec::Address;

use crate::{Service, ServiceError};

use super::execution::address;
use super::refused;
use super::scheme::Scheme;
use super::state::Pending;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Cancel {
    wallet: String,
    /// A nonce account of the wallet. Without it, the cancel moves the main nonce.
    lane: Option<String>,
    payer: String,
}

pub(crate) async fn cancel(service: &Service, request: Cancel) -> Result<Value, ServiceError> {
    let vector = address(&request.wallet)?;
    let payer = address(&request.payer)?;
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
    let signature = scheme.signature_slot();
    let cancel =
        VectorCancel { core: programs.core, wallet, signature, cluster: service.cluster, lane, fee_payer: payer };
    let call = VectorCall::cancel(&cancel).map_err(refused)?;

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
        relay: false,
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
