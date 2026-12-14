use std::num::NonZeroU64;
use std::time::Instant;

use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};
use solana_signature::Signature;

use sdp_intents_chain::Freshness;
use sdp_intents_check_call::relay_payer::RELAY_BUDGET;
use sdp_intents_check_call::vector::{
    bind_message, derive_wallet, initialize_steps, GuardAccounts, MessageAge, VectorPrograms, VectorTerms,
    VectorWallet, CLOCK_SKEW_SECONDS,
};
use sdp_intents_client::json::{base58, base64, from_base58};
use sdp_intents_client::message::{MessageVersion, WireMessage};
use sdp_intents_engine::Rent;
use sdp_intents_owner_schemes::ml_dsa_44::verify_public_key;
use sdp_intents_planner::{with_decimals, Budget, Instruction, Transaction};
use sdp_intents_spec::scope::Scope;
use sdp_intents_spec::vector_identity::VectorIdentityTail;
use sdp_intents_spec::{Address, REGISTRY_PROGRAM};

use crate::planning::{lookup_tables, planned, rent_cap, Planning};
use crate::requests::plan::{JsonInteger, PlanOptions, PlanRequest};
use crate::{Service, ServiceError};

use super::buffer::SignatureBuffer;
use super::cancel::{read_lane, wallet_and_lane};
use super::refused;
use super::scheme::Scheme;
use super::state::{MigrationTarget, Pending};

const MIGRATE_INTERFACE: &str = "chewing.glass/vector.migrate";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Create {
    owner: String,
    #[serde(default)]
    scheme: Scheme,
    payer: String,
    scope: Option<String>,
    index: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Prepare {
    wallet: String,
    plan: PlanRequest,
    #[serde(default)]
    relay: bool,
    #[serde(default)]
    lookup_tables: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Submit {
    preview: String,
    signature: String,
}

pub(crate) async fn create(service: &Service, request: Create) -> Result<Value, ServiceError> {
    let key = request.scheme.parse_key(&request.owner)?;
    let payer = address(&request.payer)?;
    let scope = request.scope.as_deref().map(address).transpose()?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let verifier = request.scheme.verifier(&programs);
    let tail = VectorIdentityTail { scope, index: request.index };
    let wallet = derive_wallet(&programs.core, &verifier, &key, tail).map_err(refused)?;
    let policy = scope_policy(service, scope, Some(wallet.system)).await?;
    let steps = initialize_steps(programs, verifier, payer, &key, tail).map_err(refused)?;
    let mut registration = scope
        .zip(policy.guard)
        .map(|(scope, guard)| super::setup::guard_registration(payer, scope, wallet.system, guard));
    let recent = service.chain.latest_blockhash().await?;
    let messages = steps
        .into_iter()
        .enumerate()
        .map(|(position, step)| {
            let instructions = registration.take().into_iter().chain([step]).collect();

            let distinct = Budget {
                compute_unit_limit: Budget::MAXIMUM
                    .compute_unit_limit
                    .saturating_sub(u32::try_from(position).unwrap_or(0)),
                ..Budget::MAXIMUM
            };

            compile(payer, instructions, &recent, distinct)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let answer = json!({
        "wallet": base58(&wallet.vector),
        "systemWallet": base58(&wallet.system),
        "lastValidBlockHeight": recent.last_valid_block_height,
        "index": tail.index,
    });

    Ok(match (request.scheme, messages.as_slice()) {
        (Scheme::Ed25519, [only]) => with_field(answer, "messageBytes", json!(only)),
        _ => with_field(answer, "messages", json!(messages)),
    })
}

/// The base64 v1 message of `instructions` that `payer` pays for and signs. Two steps that differ only
/// in the compute limit stay two transactions that the cluster does not merge as a duplicate.
pub(super) fn compile(
    payer: Address,
    instructions: Vec<Instruction>,
    blockhash: &sdp_intents_chain::RecentBlockhash,
    budget: Budget,
) -> Result<String, ServiceError> {
    let transaction = Transaction { fee_payer: payer, instructions, budget, priority_fee_lamports: 0 };
    let message = WireMessage::compile(&transaction, blockhash.blockhash, MessageVersion::V1, &[])?;
    message.check_size()?;

    Ok(base64(message.bytes()))
}

pub(crate) async fn prepare(service: &Service, request: Prepare) -> Result<Value, ServiceError> {
    let vector = address(&request.wallet)?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let account = account(service, &vector).await?;
    let wallet = VectorWallet::read(programs, vector, account.owner, &account.data).map_err(refused)?;
    let scheme =
        Scheme::of_verifier(&programs, &wallet.verifier).ok_or_else(|| refused("unsupported Vector verifier"))?;
    if scheme == Scheme::MlDsa44 && request.relay {
        return Err(refused("the Vector relay takes Ed25519 owners, because it cannot write a signature buffer"));
    }

    let settings =
        scope_policy(service, Some(wallet.tail.effective_scope(service.cluster)), Some(wallet.addresses.system))
            .await?;
    let migration = migration_target(&request.plan)?;
    let mut plan = request.plan;
    let rent = match migration {
        Some(_) => RentPayer::FeePayer,
        None => RentPayer::System(wallet.addresses.system),
    };
    let relay = configure(service, &mut plan, wallet.addresses.system, settings.maximum_age, request.relay, rent)?;
    // The Vector account signs a Migrate, so the wallet's label book does not apply to it.
    if migration.is_some() {
        plan.labels = None;
    }
    let Planning::Planned(planned) = planned(service, &plan, None, None).await? else {
        return Err(refused("a wallet preview needs a checked plan"));
    };
    if let RentPayer::System(system) = rent {
        require_rent_funds(service, &system, rent_cap(&planned.plan.transaction)?, relay).await?;
    }

    let now = chain_time(service).await?;
    let terms = VectorTerms {
        core: programs.core,
        wallet,
        cluster: service.cluster,
        issued_at: now.saturating_sub(CLOCK_SKEW_SECONDS),
        now,
        maximum_age: settings.maximum_age,
        relay,
        guard: settings.guard,
    };
    let call = sdp_intents_check_call::vector::VectorCall::from_plan(&planned.plan, &terms).map_err(refused)?;
    let preview = base58(&sdp_intents_client::fresh_address());
    let tables = request.lookup_tables.iter().map(|text| address(text)).collect::<Result<Vec<_>, _>>()?;
    if request.relay && !tables.is_empty() {
        return Err(refused("the Vector relay takes a transaction without address lookup tables"));
    }

    let [intent] = planned.plan.intents.as_slice() else {
        return Err(refused("a wallet preview needs one checked intent"));
    };

    // The unsigned transaction that a wallet reviews the text against. A zero blockhash cannot land.
    let unsigned =
        WireMessage::compile(&call.transaction, sdp_intents_client::Blockhash::default(), MessageVersion::V1, &[])?;
    let shown = sdp_intents_client::json::intent_json(intent);
    let field = |name: &str| shown.get(name).cloned().unwrap_or(Value::Null);
    let answer = json!({
        "display": field("display"),
        "guarantees": field("guarantees"),
        "keptOutputs": field("keptOutputs"),
        "preview": preview,
        "text": call.text,
        "message": base64(unsigned.bytes()),
        "scheme": scheme,
        "signer": scheme.key_text(&call.key),
        "wallet": base58(&vector),
        "systemWallet": base58(&wallet.addresses.system),
    });
    let pending = Pending {
        call,
        relay: request.relay,
        verifier: wallet.verifier,
        vector,
        migration,
        saved: Instant::now(),
        tables,
    };
    service.vector_wallets.save(preview, pending)?;

    Ok(answer)
}

pub(crate) async fn submit(service: &Service, request: Submit) -> Result<Value, ServiceError> {
    let pending = service.vector_wallets.load(&request.preview)?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let scheme =
        Scheme::of_verifier(&programs, &pending.verifier).ok_or_else(|| refused("unsupported Vector verifier"))?;
    let signature = base64::engine::general_purpose::STANDARD
        .decode(request.signature)
        .map_err(|error| refused(error.to_string()))?;
    check_signature(scheme, &pending, &signature)?;

    let accounts = wallet_and_lane(service, pending.vector, pending.call.lane).await?;
    let [Some(account), lane_account @ ..] = accounts.as_slice() else {
        return Err(refused("the on-chain account does not exist"));
    };
    let wallet = VectorWallet::read(programs, pending.vector, account.owner, &account.data).map_err(refused)?;
    let lane = read_lane(programs, pending.call.lane, lane_account, &pending.vector)?;
    if wallet.effective_nonce(lane.as_ref()) != pending.call.nonce
        || wallet.key != pending.call.key
        || wallet.verifier != pending.verifier
    {
        return Err(refused("the Vector wallet changed after this preview"));
    }

    let mut transaction = match <[u8; 64]>::try_from(signature.as_slice()) {
        Ok(inline) if scheme == Scheme::Ed25519 => pending.call.signed_transaction(&inline).map_err(refused)?,
        _ => pending.call.transaction.clone(),
    };
    transaction.budget = match pending.relay {
        true => RELAY_BUDGET,
        false => Budget::MAXIMUM,
    };
    let tables = lookup_tables(&service.chain, &pending.tables).await?;
    let recent = match pending.relay {
        true => service.chain.latest_finalized_blockhash().await?,
        false => service.chain.latest_blockhash().await?,
    };
    // A v1 message has no address lookup tables, so a direct submit with tables stays v0.
    let version = match tables.is_empty() {
        true => MessageVersion::V1,
        false => MessageVersion::V0,
    };
    let provisional = WireMessage::compile(&transaction, recent.blockhash, version, &tables)?;
    bind_message(&mut transaction, &provisional.decode(&tables)?, &pending.verifier, &pending.call.nonce)
        .map_err(refused)?;
    let message = WireMessage::compile(&transaction, recent.blockhash, version, &tables)?;
    message.check_size()?;

    if let Some(target) = pending.migration {
        service.vector_wallets.claim_migration(target, pending.vector)?;
    }

    // A new account's key signs first, so a relay with one goes to `POST /v1/vector-wallets/relay`.
    if pending.relay && pending.call.new_signers.is_empty() {
        let signature = crate::kora::submit_vector(service, &message, programs, &[]).await?;

        return Ok(json!({ "signature": signature }));
    }

    let co_signers: Vec<String> = pending.call.new_signers.iter().map(base58).collect();
    let answer = json!({
        "messageBytes": base64(message.bytes()),
        "lastValidBlockHeight": recent.last_valid_block_height,
        "coSigners": co_signers,
    });
    if scheme == Scheme::Ed25519 {
        return Ok(answer);
    }

    let buffer = buffer_messages(service, &pending, &signature, &recent).await?;
    let answer = with_field(answer, "signatureBufferMessages", json!(buffer.fill));

    Ok(with_field(answer, "closeMessageBytes", json!(buffer.close)))
}

fn with_field(mut answer: Value, name: &str, value: Value) -> Value {
    if let Some(fields) = answer.as_object_mut() {
        fields.insert(name.to_owned(), value);
    }

    answer
}

/// Checks the signature over the previewed text before the service builds a transaction for it.
fn check_signature(scheme: Scheme, pending: &Pending, signature: &[u8]) -> Result<(), ServiceError> {
    let valid = match scheme {
        Scheme::Ed25519 => <[u8; 64]>::try_from(signature)
            .map_err(|_| refused("an Ed25519 signature has 64 bytes"))
            .map(|bytes| Signature::from(bytes).verify(&pending.call.key, pending.call.text.as_bytes()))?,
        Scheme::MlDsa44 => verify_public_key(&pending.call.key, pending.call.text.as_bytes(), signature).is_ok(),
    };

    valid.then_some(()).ok_or_else(|| refused("the signature does not match the Vector preview"))
}

struct BufferMessages {
    fill: Vec<String>,
    close: String,
}

/// The messages that open the signature buffer when it does not exist and write the signature into it,
/// and the message that closes it after the Verify lands. The fee payer signs each.
async fn buffer_messages(
    service: &Service,
    pending: &Pending,
    signature: &[u8],
    recent: &sdp_intents_chain::RecentBlockhash,
) -> Result<BufferMessages, ServiceError> {
    let payer = pending.call.transaction.fee_payer;
    let buffer = SignatureBuffer::new(pending.verifier, payer)?;
    let held = service.chain.accounts(&[buffer.address], Freshness::Uncached).await?.into_iter().next().flatten();
    let open = held.is_none().then(|| buffer.open());
    let instructions = open.into_iter().chain(buffer.write(signature)?).collect();

    Ok(BufferMessages {
        fill: vec![compile(payer, instructions, recent, Budget::MAXIMUM)?],
        close: compile(payer, vec![buffer.close()], recent, Budget::MAXIMUM)?,
    })
}

fn migration_target(plan: &PlanRequest) -> Result<Option<MigrationTarget>, ServiceError> {
    let Some(intent) = plan.intents.iter().find(|intent| intent.interface.split('@').next() == Some(MIGRATE_INTERFACE))
    else {
        return Ok(None);
    };

    let input = |name: &str| {
        intent
            .inputs
            .get(name)
            .and_then(Value::as_str)
            .and_then(from_base58)
            .ok_or_else(|| refused("a Vector migration names its verifier and key as base58 addresses"))
    };

    Ok(Some(MigrationTarget { verifier: input("verifier")?, key: input("key")? }))
}

/// Who pays the rent of a span. The relayer never pays it.
#[derive(Clone, Copy)]
enum RentPayer {
    /// The wallet's system wallet, which signs the span by seeds.
    System(Address),
    /// The external fee payer. A Migrate needs it, because the Vector account signs a Migrate and
    /// the system wallet cannot sign beside it.
    FeePayer,
}

fn configure(
    service: &Service,
    request: &mut PlanRequest,
    wallet: Address,
    maximum: MessageAge,
    relay: bool,
    rent: RentPayer,
) -> Result<Option<NonZeroU64>, ServiceError> {
    request.cluster =
        sdp_intents_spec::cluster::genesis_hash(service.cluster.name()).map(|_| service.cluster.name().to_owned());
    let book = sdp_intents_registry_client::labels_address(&wallet, "").map_err(|error| refused(error.to_string()))?;
    request.labels = Some(base58(&book));
    let options = request.options.get_or_insert_default();
    let available = u64::from(maximum.seconds()).saturating_sub(CLOCK_SKEW_SECONDS);
    let lifetime = options.valid_for_seconds.get_or_insert(JsonInteger::Number(available.min(60)));
    if lifetime.number()? > available {
        return Err(refused("validForSeconds exceeds the wallet's signed window"));
    }

    let payers = request.payers.get_or_insert_default();
    match rent {
        RentPayer::System(system) => {
            let system = base58(&system);
            if payers.rent.as_ref().is_some_and(|requested| requested != &system) {
                return Err(refused("a Vector wallet pays its own rent, so the rent payer is its system wallet"));
            }

            payers.rent = Some(system);
        }
        RentPayer::FeePayer if relay => {
            return Err(refused("a Migrate needs an external fee payer, because the relayer never pays rent"));
        }
        RentPayer::FeePayer => payers.rent.clone_from(&payers.fee),
    }

    if relay {
        refuse_priority_fee(options)?;
        let relay = service.relay.as_ref().ok_or_else(|| refused("no local Kora is configured"))?;
        let fee = relay.fee();
        let payer = base58(&relay.payer());
        if fee.mint != Address::default()
            || fee.recipient != relay.payer()
            || payers.fee.as_ref().is_some_and(|requested| requested != &payer)
        {
            return Err(refused("a Vector relay quotes SOL to its own fee payer"));
        }

        payers.fee = Some(payer);
        return Ok(Some(fee.amount));
    }

    if payers.fee.is_none() {
        return Err(refused("a Vector wallet needs an external fee payer"));
    }

    Ok(None)
}

/// The system wallet pays the rent and the relay fee, and keeps the rent-exempt minimum of an empty
/// account. A wallet with less fails on chain, so the owner learns it before signing.
async fn require_rent_funds(
    service: &Service,
    system: &Address,
    rent_cap: u64,
    relay: Option<NonZeroU64>,
) -> Result<(), ServiceError> {
    if rent_cap == 0 {
        return Ok(());
    }

    let kept = Rent::HIGHEST.exempt_minimum(0).ok_or_else(|| refused("the rent minimum overflows"))?;
    let needed = [rent_cap, relay.map_or(0, NonZeroU64::get), kept]
        .into_iter()
        .try_fold(0u64, u64::checked_add)
        .ok_or_else(|| refused("the rent cap is too large"))?;
    let held = service.chain.accounts(&[*system], Freshness::Uncached).await?;
    let balance = held.into_iter().next().flatten().map_or(0, |account| account.lamports);

    match balance < needed {
        true => Err(refused(format!(
            "the wallet needs {} SOL for rent; add SOL to {}",
            with_decimals(needed.to_string(), Some(9)),
            base58(system)
        ))),
        false => Ok(()),
    }
}

/// Kora pays the network fee of a relay, and the gateway admits no priority fee.
fn refuse_priority_fee(options: &PlanOptions) -> Result<(), ServiceError> {
    match options.priority_fee_lamports.as_ref().map(JsonInteger::number).transpose()? {
        None | Some(0) => Ok(()),
        Some(_) => Err(refused("a Vector relay pays no priority fee")),
    }
}

/// The Unix time of the Clock sysvar, which the program that checks a text's window reads.
async fn chain_time(service: &Service) -> Result<u64, ServiceError> {
    let clock =
        Address(solana_address::Address::from_str_const("SysvarC1ock11111111111111111111111111111111").to_bytes());
    let accounts = service.chain.accounts(&[clock], Freshness::Live).await?;
    let bytes = accounts
        .first()
        .and_then(Option::as_ref)
        .and_then(|clock| clock.data.get(32..40))
        .and_then(|bytes| bytes.first_chunk::<8>())
        .ok_or_else(|| refused("the Clock sysvar is invalid"))?;

    u64::try_from(i64::from_le_bytes(*bytes)).map_err(|_| refused("the Clock sysvar time is invalid"))
}

pub(super) fn address(text: &str) -> Result<Address, ServiceError> {
    from_base58(text).ok_or_else(|| refused("invalid base58 address"))
}

pub(super) async fn account(
    service: &Service,
    address: &Address,
) -> Result<sdp_intents_planner::Account, ServiceError> {
    service
        .chain
        .accounts(&[*address], Freshness::Uncached)
        .await?
        .into_iter()
        .next()
        .flatten()
        .ok_or_else(|| refused("the on-chain account does not exist"))
}

struct ScopePolicy {
    maximum_age: MessageAge,
    guard: Option<GuardAccounts>,
}

async fn scope_policy(
    service: &Service,
    scope: Option<Address>,
    system: Option<Address>,
) -> Result<ScopePolicy, ServiceError> {
    let Some(address) = scope else {
        return Ok(ScopePolicy { maximum_age: MessageAge::DEFAULT, guard: None });
    };
    let scope = account(service, &address).await?;
    if scope.owner != REGISTRY_PROGRAM {
        return Err(refused("the scope is not owned by the registry"));
    }

    let scope = Scope::parse(&scope.data).map_err(|error| refused(error.to_string()))?;
    let maximum_age =
        MessageAge::try_from(scope.header.maximum_age.get()).map_err(|error| refused(error.to_string()))?;
    let target = scope.header.guard().map_err(|error| refused(error.to_string()))?;
    let guard = target
        .zip(system)
        .map(|(guard, wallet)| GuardAccounts::derive(guard, &address, &wallet))
        .transpose()
        .map_err(refused)?;

    Ok(ScopePolicy { maximum_age, guard })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(priority_fee_lamports: Option<JsonInteger>) -> PlanOptions {
        PlanOptions { priority_fee_lamports, ..PlanOptions::default() }
    }

    #[test]
    fn a_relay_refuses_a_priority_fee() {
        assert!(refuse_priority_fee(&options(None)).is_ok());
        assert!(refuse_priority_fee(&options(Some(JsonInteger::Number(0)))).is_ok());

        for priced in [JsonInteger::Number(1), JsonInteger::Decimal("5000".to_owned())] {
            let refused = refuse_priority_fee(&options(Some(priced))).err().map(|error| error.message);

            assert_eq!(refused.as_deref(), Some("a Vector relay pays no priority fee"));
        }
    }
}
