use serde::{Deserialize, Serialize};

use intents_check_call::vector::{derive_wallet, initialize_steps, VectorPrograms};
use intents_client::json::{base58, base64};
use intents_client::message::{MessageVersion, WireMessage};
use intents_planner::{Budget, Instruction, Transaction};
use intents_registry_client::own_scope_address;
use intents_spec::Address;
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};

use crate::requests::plan::JsonInteger;
use crate::requests::wire::WireAddress;
use crate::{Service, ServiceError};

use super::refused;
use super::scheme::Scheme;
use super::scope_policy::scope_policy;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Create {
    owner: String,
    #[serde(default)]
    scheme: Scheme,
    payer: WireAddress,
    /// A shared scope that the wallet's first text follows. The create registers the wallet with
    /// each guard of that scope.
    follows: Option<WireAddress>,
    index: u16,
    /// Lamports that the create sends from the payer to the system wallet. The wallet then pays the
    /// rent of its first signed text, such as the label book that opens the bunker.
    #[serde(default)]
    fund_lamports: Option<JsonInteger>,
}

/// The messages that open the wallet, which the payer signs and sends in order, each after the one
/// before lands. An Ed25519 create is one message.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Created {
    wallet: String,
    system_wallet: String,
    last_valid_block_height: u64,
    index: u16,
    /// The wallet's own scope.
    scope: String,
    messages: Vec<String>,
}

pub(crate) async fn create(service: &Service, request: Create) -> Result<Created, ServiceError> {
    let key = request.scheme.parse_key(&request.owner)?;
    let WireAddress(payer) = request.payer;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let verifier = request.scheme.verifier(&programs);
    let tail = VectorIdentityTail { scope: VectorScope::Own, index: request.index };
    let wallet = derive_wallet(&programs.core, &verifier, &key, tail).map_err(refused)?;
    let scope_address = own_scope(&wallet.system)?;
    let steps = initialize_steps(programs, verifier, payer, &key, tail).map_err(refused)?;
    let guards = match request.follows {
        Some(WireAddress(scope)) => {
            let policy = scope_policy(service, scope, wallet.system).await?;

            policy.registrations(&policy.known_guards()?, payer, wallet.system)
        }
        None => Vec::new(),
    };
    let funding = request.fund_lamports.as_ref().map(JsonInteger::number).transpose()?.filter(|lamports| *lamports > 0);
    let funding = funding.map(|lamports| super::setup::system_transfer(payer, wallet.system, lamports));
    let mut preamble: Vec<Instruction> =
        [super::setup::own_scope_creation(payer, wallet.system)?].into_iter().chain(guards).chain(funding).collect();
    let recent = service.chain.latest_blockhash().await?;
    let messages = steps
        .into_iter()
        .enumerate()
        .map(|(position, step)| {
            let instructions = preamble.drain(..).chain([step]).collect();

            let distinct = Budget {
                compute_unit_limit: Budget::MAXIMUM
                    .compute_unit_limit
                    .saturating_sub(u32::try_from(position).unwrap_or(0)),
                ..Budget::MAXIMUM
            };

            compile(payer, instructions, &recent, distinct)
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Created {
        wallet: base58(&wallet.vector),
        system_wallet: base58(&wallet.system),
        last_valid_block_height: recent.last_valid_block_height,
        index: tail.index,
        scope: base58(&scope_address),
        messages,
    })
}

/// The registry account address of a wallet's own scope, which the registry reads as the scope of
/// the system wallet.
pub(super) fn own_scope(system: &Address) -> Result<Address, ServiceError> {
    own_scope_address(system).map_err(|error| refused(error.to_string()))
}

/// The base64 v1 message of `instructions` that `payer` pays for and signs. Two steps that differ only
/// in the compute limit stay two transactions that the cluster does not merge as a duplicate.
pub(super) fn compile(
    payer: Address,
    instructions: Vec<Instruction>,
    blockhash: &intents_chain::RecentBlockhash,
    budget: Budget,
) -> Result<String, ServiceError> {
    let transaction = Transaction { fee_payer: payer, instructions, budget, priority_fee_lamports: 0 };
    let message = WireMessage::compile(&transaction, blockhash.blockhash, MessageVersion::V1, &[])?;
    message.check_size()?;

    Ok(base64(message.bytes()))
}
