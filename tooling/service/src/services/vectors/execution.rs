use std::num::NonZeroU64;
use std::time::Instant;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use solana_signature::Signature;

use intents_chain::{Freshness, RecentBlockhash};
use intents_check_call::relay_payer::RELAY_BUDGET;
use intents_check_call::vector::{
    bind_message, derive_wallet, initialize_steps, CallError, GuardAccounts, MessageAge, SignatureSlot, VectorPrograms,
    VectorTerms, VectorTransaction, VectorWallet, CLOCK_SKEW_SECONDS,
};
use intents_client::json::{base58, base64, from_base58};
use intents_client::message::{LookupTable, MessageVersion, WireMessage};
use intents_engine::Rent;
use intents_owner_schemes::ml_dsa_44::verify_public_key;
use intents_planner::{with_decimals, Budget, Instruction, Plan, Transaction};
use intents_registry_client::find_program_address;
use intents_spec::registry::scope::Scope;
use intents_spec::registry::vector_identity::{VectorIdentityTail, VectorScope};
use intents_spec::{Address, REGISTRY_PROGRAM};

use crate::planning::{lookup_tables, planned_until, rent_cap, PlanTerms, Planned, Planning};
use crate::requests::plan::{JsonInteger, PlanOptions, PlanRequest};
use crate::{Service, ServiceError};

use super::buffer::SignatureBuffer;
use super::cancel::{read_lane, wallet_and_lane};
use super::refused;
use super::scheme::Scheme;
use super::slot::holds_inline_signature;
use super::state::{MigrationTarget, Pending};

const MIGRATE_INTERFACE: &str = "chewing.glass/vector.migrate";

/// The default time from the Clock to a text's end. The owner reads the text and approves it in a
/// wallet within this time.
const DEFAULT_LIFETIME_SECONDS: u64 = 120;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Create {
    owner: String,
    #[serde(default)]
    scheme: Scheme,
    payer: String,
    scope: Option<String>,
    index: u16,
    /// Lamports that the create sends from the payer to the system wallet. The wallet then pays the
    /// rent of its first signed text, such as the label book that opens the bunker.
    #[serde(default)]
    fund_lamports: Option<JsonInteger>,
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
    /// The page's Ed25519 payer. It writes and funds the signature buffer of a relayed ML-DSA-44 text.
    #[serde(default)]
    signature_writer: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Submit {
    preview: String,
    signature: String,
    /// The base64 header of the off-chain message that the owner's wallet signed around the text.
    /// Without it, the owner signed the raw text.
    #[serde(default)]
    envelope: Option<String>,
}

pub(crate) async fn create(service: &Service, request: Create) -> Result<Value, ServiceError> {
    let key = request.scheme.parse_key(&request.owner)?;
    let payer = address(&request.payer)?;
    let scope = match request.scope.as_deref() {
        Some(text) => VectorScope::Shared(address(text)?),
        None => VectorScope::Own,
    };
    let programs = VectorPrograms::for_cluster(service.cluster);
    let verifier = request.scheme.verifier(&programs);
    let tail = VectorIdentityTail { scope, index: request.index };
    let wallet = derive_wallet(&programs.core, &verifier, &key, tail).map_err(refused)?;
    let scope_address = scope_address(&scope, &wallet.system)?;
    let steps = initialize_steps(programs, verifier, payer, &key, tail).map_err(refused)?;
    let mut preamble = match scope {
        VectorScope::Own => vec![super::setup::own_scope_creation(payer, wallet.system)?],
        VectorScope::Shared(_) => {
            let policy = scope_policy(service, scope_address, ScopeKind::Shared, wallet.system).await?;

            policy
                .guards
                .into_iter()
                .map(|guard| super::setup::guard_registration(payer, policy.governing, wallet.system, guard))
                .collect()
        }
    };
    let funding = request.fund_lamports.as_ref().map(JsonInteger::number).transpose()?.filter(|lamports| *lamports > 0);
    preamble.extend(funding.map(|lamports| super::setup::system_transfer(payer, wallet.system, lamports)));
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
    let answer = json!({
        "wallet": base58(&wallet.vector),
        "systemWallet": base58(&wallet.system),
        "lastValidBlockHeight": recent.last_valid_block_height,
        "index": tail.index,
        "scope": base58(&scope_address),
        "scopeKind": ScopeKind::of(&scope),
    });

    Ok(match (request.scheme, messages.as_slice()) {
        (Scheme::Ed25519, [only]) => with_field(answer, "messageBytes", json!(only)),
        _ => with_field(answer, "messages", json!(messages)),
    })
}

/// The registry account address of a wallet's scope.
pub(super) fn scope_address(scope: &VectorScope, system: &Address) -> Result<Address, ServiceError> {
    scope
        .address(system, |seeds| find_program_address(seeds, &REGISTRY_PROGRAM).ok())
        .map_err(|error| refused(error.to_string()))
}

/// Whether the scope belongs to one wallet or other wallets can name it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum ScopeKind {
    Own,
    Shared,
}

impl ScopeKind {
    pub(super) fn of(scope: &VectorScope) -> Self {
        match scope {
            VectorScope::Own => Self::Own,
            VectorScope::Shared(_) => Self::Shared,
        }
    }

    fn missing(self) -> &'static str {
        match self {
            Self::Own => "the wallet's own scope does not exist; create the own scope first",
            Self::Shared => "the scope does not exist",
        }
    }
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

pub(crate) async fn prepare(service: &Service, request: Prepare) -> Result<Value, ServiceError> {
    let vector = address(&request.wallet)?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let account = account(service, &vector).await?;
    let wallet = VectorWallet::read(programs, vector, account.owner, &account.data).map_err(refused)?;
    let scheme =
        Scheme::of_verifier(&programs, &wallet.verifier).ok_or_else(|| refused("unsupported Vector verifier"))?;
    let scope = scope_address(&wallet.tail.scope, &wallet.addresses.system)?;
    let settings = scope_policy(service, scope, ScopeKind::of(&wallet.tail.scope), wallet.addresses.system).await?;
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
    let setup = migration_setup(service, &wallet, &plan).await?;
    let now = chain_time(service).await?;
    let issued_at = now.saturating_sub(CLOCK_SKEW_SECONDS);
    let plan_terms =
        PlanTerms { expires_at: None, principal: Some(wallet.addresses.system), issued_at, relay_fee: relay };
    let planned = planned_text(service, &plan, plan_terms, now).await?.plan;
    if let RentPayer::System(system) = rent {
        require_rent_funds(service, &system, rent_cap(&planned.transaction)?, relay).await?;
    }

    let signature_writer = request.signature_writer.as_deref().map(address).transpose()?;
    if signature_writer.is_some() && !(request.relay && scheme == Scheme::MlDsa44) {
        return Err(refused("signatureWriter applies to a relayed ML-DSA-44 owner only"));
    }

    let tables = request.lookup_tables.iter().map(|text| address(text)).collect::<Result<Vec<_>, _>>()?;
    if request.relay && !tables.is_empty() {
        return Err(refused("the Vector relay takes a transaction without address lookup tables"));
    }

    let mut terms = VectorTerms {
        cluster: service.cluster,
        signature: SignatureSlot::Inline,
        issued_at,
        now,
        maximum_age: settings.maximum_age,
        relay_fee: relay,
        lane: None,
    };
    let mut call = vector_transaction(&planned, &wallet, &terms).map_err(refused)?;
    if scheme == Scheme::MlDsa44 {
        let sized = submitted_transaction(&call.transaction, request.relay, &setup.instructions);
        if !holds_inline_signature(&sized, !tables.is_empty())? {
            let relay_payer = request.relay.then(|| relay_quote(service)).transpose()?.map(|quote| quote.payer);
            let writer = buffer_writer(relay_payer, signature_writer, call.transaction.fee_payer)?;
            terms.signature = SignatureSlot::Buffer { writer };
            call = vector_transaction(&planned, &wallet, &terms).map_err(refused)?;
        }
    }

    let preview = base58(&intents_client::fresh_address());

    // The unsigned transaction that a wallet reviews the text against. A zero blockhash cannot land.
    let unsigned =
        WireMessage::compile(&call.transaction, intents_client::Blockhash::default(), MessageVersion::V1, &[])?;
    let shown: Vec<Value> = planned.intents.iter().map(intents_client::json::intent_json).collect();
    let list = |name: &str| {
        Value::Array(
            shown.iter().filter_map(|intent| intent.get(name)).filter_map(Value::as_array).flatten().cloned().collect(),
        )
    };
    let display = shown
        .iter()
        .filter_map(|intent| intent.get("display"))
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("; ");
    let answer = json!({
        "display": display,
        "guarantees": list("guarantees"),
        "keptOutputs": list("keptOutputs"),
        "preview": preview,
        "text": call.text.signed,
        "message": base64(unsigned.bytes()),
        "scheme": scheme,
        "signer": scheme.key_text(&call.key),
        "wallet": base58(&vector),
        "systemWallet": base58(&wallet.addresses.system),
        "alsoRuns": setup.descriptions(),
    });
    let pending = Pending {
        call,
        relay: request.relay,
        verifier: wallet.verifier,
        vector,
        migration,
        preamble: setup.instructions,
        saved: Instant::now(),
        tables,
    };
    service.vector_wallets.save(preview, pending)?;

    Ok(answer)
}

/// The checked plan of every intent of the request, as one `execute` that one text approves.
async fn planned_text(
    service: &Service,
    plan: &PlanRequest,
    terms: PlanTerms,
    now: u64,
) -> Result<Planned, ServiceError> {
    let lifetime = plan.options.as_ref().and_then(|options| options.valid_for_seconds.as_ref());
    let expires_at = lifetime.map(JsonInteger::number).transpose()?.and_then(|seconds| now.checked_add(seconds));
    match planned_until(service, plan, None, PlanTerms { expires_at, ..terms }).await? {
        Planning::Planned(planned) => Ok(*planned),
        Planning::Build(_) => Err(refused("a wallet preview needs a checked plan")),
    }
}

/// The plan as a Vector transaction: a `runs: direct` intent as its built instructions, and any
/// other plan as its `execute`.
fn vector_transaction(
    plan: &Plan,
    wallet: &VectorWallet<'_>,
    terms: &VectorTerms,
) -> Result<VectorTransaction, CallError> {
    match plan.intents.iter().any(|intent| intent.direct.is_some()) {
        true => VectorTransaction::direct(plan, wallet, terms),
        false => VectorTransaction::execute(plan, wallet, terms),
    }
}

pub(crate) async fn submit(service: &Service, request: Submit) -> Result<Value, ServiceError> {
    let pending = service.vector_wallets.load(&request.preview)?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let scheme =
        Scheme::of_verifier(&programs, &pending.verifier).ok_or_else(|| refused("unsupported Vector verifier"))?;
    let decode =
        |text: &str| base64::engine::general_purpose::STANDARD.decode(text).map_err(|error| refused(error.to_string()));
    let signature = decode(&request.signature)?;
    let envelope = request.envelope.as_deref().map(decode).transpose()?.unwrap_or_default();
    let signed = pending.call.signed_text(envelope).map_err(refused)?;
    check_signature(scheme, &pending, signed.message(), &signature)?;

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

    let transaction =
        submitted_transaction(&signed.transaction(&signature).map_err(refused)?, pending.relay, &pending.preamble);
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
    let submitted = SubmittedMessage { transaction, tables: &tables, version, pending: &pending };
    let message = submitted.compile(recent)?;

    if let Some(target) = pending.migration {
        service.vector_wallets.claim_migration(target, pending.vector)?;
    }

    // A new key or a signature buffer needs the page's steps first, so that relay goes to
    // `POST /v1/vector-wallets/relay`.
    if pending.relay && pending.call.new_signers.is_empty() && pending.call.signature == SignatureSlot::Inline {
        let signature = submitted.relay(service, &message, programs).await?;

        return Ok(json!({ "signature": signature }));
    }

    let co_signers: Vec<String> = pending.call.new_signers.iter().map(base58).collect();
    let answer = json!({
        "messageBytes": base64(message.bytes()),
        "lastValidBlockHeight": recent.last_valid_block_height,
        "coSigners": co_signers,
    });
    let SignatureSlot::Buffer { writer } = pending.call.signature else {
        return Ok(answer);
    };

    let buffer = buffer_messages(service, &pending, writer, &signature, &recent).await?;
    let answer = with_field(answer, "signatureBufferMessages", json!(buffer.fill));
    let answer = with_field(answer, "closeMessageBytes", json!(buffer.close));

    Ok(match pending.relay {
        true => with_field(answer, "signatureWriter", json!(base58(&writer))),
        false => answer,
    })
}

/// The transaction that `submit` lands, before it has a blockhash.
struct SubmittedMessage<'a> {
    transaction: Transaction,
    tables: &'a [LookupTable],
    version: MessageVersion,
    pending: &'a Pending,
}

impl SubmittedMessage<'_> {
    /// The message at `recent`, with the Verify bound to the compiled account flags.
    fn compile(&self, recent: RecentBlockhash) -> Result<WireMessage, ServiceError> {
        let mut transaction = self.transaction.clone();
        let provisional = WireMessage::compile(&transaction, recent.blockhash, self.version, self.tables)?;
        let compiled = provisional.decode(self.tables)?;
        bind_message(&mut transaction, &compiled, &self.pending.verifier, &self.pending.call.nonce).map_err(refused)?;
        let message = WireMessage::compile(&transaction, recent.blockhash, self.version, self.tables)?;
        message.check_size()?;

        Ok(message)
    }

    /// Kora sends `message`. When Kora does not find its blockhash, the message takes a new
    /// `finalized` blockhash and Kora gets it once more. The owner signed the text, which holds no
    /// blockhash, so the owner's signature stays valid.
    async fn relay(
        &self,
        service: &Service,
        message: &WireMessage,
        programs: VectorPrograms,
    ) -> Result<String, ServiceError> {
        match crate::kora::submit_vector(service, message, programs, &[], None).await {
            Err(error) if crate::kora::names_unknown_blockhash(&error) => {
                let message = self.compile(service.chain.refreshed_finalized_blockhash().await?)?;

                crate::kora::submit_vector(service, &message, programs, &[], None).await
            }
            sent => sent,
        }
    }
}

/// The writer of a signature buffer. A relay needs the page's own writer, and Kora never writes it.
/// A direct send uses the fee payer.
fn buffer_writer(
    relay_payer: Option<Address>,
    requested: Option<Address>,
    fee_payer: Address,
) -> Result<Address, ServiceError> {
    match (relay_payer, requested) {
        (None, _) => Ok(fee_payer),
        (Some(_), None) => Err(refused(
            "the transaction does not hold the ML-DSA-44 signature, and the relay needs signatureWriter for a buffered text; send it without the relay",
        )),
        (Some(kora), Some(writer)) if writer == kora => {
            Err(refused("signatureWriter must not be the relay's fee payer"))
        }
        (Some(_), Some(writer)) => Ok(writer),
    }
}

/// The transaction that `submit` lands: the signed call with the relay's or the direct budget and the
/// permissionless preamble in front.
fn submitted_transaction(signed: &Transaction, relay: bool, preamble: &[Instruction]) -> Transaction {
    let mut transaction = signed.clone();
    transaction.budget = match relay {
        true => RELAY_BUDGET,
        false => Budget::MAXIMUM,
    };
    transaction.instructions.splice(0..0, preamble.iter().cloned());

    transaction
}

fn with_field(mut answer: Value, name: &str, value: Value) -> Value {
    if let Some(fields) = answer.as_object_mut() {
        fields.insert(name.to_owned(), value);
    }

    answer
}

/// Checks the signature over the previewed text, raw or in its envelope, before the service builds a
/// transaction for it.
fn check_signature(scheme: Scheme, pending: &Pending, message: &[u8], signature: &[u8]) -> Result<(), ServiceError> {
    let valid = match scheme {
        Scheme::Ed25519 => <[u8; 64]>::try_from(signature)
            .map_err(|_| refused("an Ed25519 signature has 64 bytes"))
            .map(|bytes| Signature::from(bytes).verify(&pending.call.key, message))?,
        Scheme::MlDsa44 => verify_public_key(&pending.call.key, message, signature).is_ok(),
    };

    valid.then_some(()).ok_or_else(|| refused("the signature does not match the Vector preview"))
}

struct BufferMessages {
    fill: Vec<String>,
    close: String,
}

/// The messages that open the signature buffer when it does not exist and write the signature into it,
/// and the message that closes it after the Verify lands. The writer signs and pays each.
async fn buffer_messages(
    service: &Service,
    pending: &Pending,
    payer: Address,
    signature: &[u8],
    recent: &intents_chain::RecentBlockhash,
) -> Result<BufferMessages, ServiceError> {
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

/// The longest lifetime that a text can have, because its start is `CLOCK_SKEW_SECONDS` before the
/// Clock.
fn available_lifetime(maximum: MessageAge) -> u64 {
    u64::from(maximum.seconds()).saturating_sub(CLOCK_SKEW_SECONDS)
}

fn default_lifetime(maximum: MessageAge) -> u64 {
    available_lifetime(maximum).min(DEFAULT_LIFETIME_SECONDS)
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
        intents_spec::chain::cluster::genesis_hash(service.cluster.name()).map(|_| service.cluster.name().to_owned());
    let book = intents_registry_client::labels_address(&wallet, "").map_err(|error| refused(error.to_string()))?;
    request.labels = Some(base58(&book));
    let options = request.options.get_or_insert_default();
    let available = available_lifetime(maximum);
    let lifetime = options.valid_for_seconds.get_or_insert(JsonInteger::Number(default_lifetime(maximum)));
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
        let quote = relay_quote(service)?;
        let payer = base58(&quote.payer);
        if payers.fee.as_ref().is_some_and(|requested| requested != &payer) {
            return Err(refused("a Vector relay quotes SOL to its own fee payer"));
        }

        payers.fee = Some(payer);
        return Ok(Some(quote.amount));
    }

    if payers.fee.is_none() {
        return Err(refused("a Vector wallet needs an external fee payer"));
    }

    Ok(None)
}

/// The relay's fee in SOL and the fee payer that receives it.
pub(super) struct RelayQuote {
    pub(super) amount: NonZeroU64,
    pub(super) payer: Address,
}

/// The configured quote. A Vector relay takes SOL, paid to its own fee payer.
pub(super) fn relay_quote(service: &Service) -> Result<RelayQuote, ServiceError> {
    let relay = service.relay.as_ref().ok_or_else(|| refused("no local Kora is configured"))?;
    let fee = relay.fee();
    if fee.mint != Address::default() || fee.recipient != relay.payer() {
        return Err(refused("a Vector relay quotes SOL to its own fee payer"));
    }

    Ok(RelayQuote { amount: fee.amount, payer: relay.payer() })
}

/// The system wallet pays the rent and the relay fee, and keeps the rent-exempt minimum of an empty
/// account. A wallet with less fails on chain, so the owner learns it before signing.
pub(super) async fn require_rent_funds(
    service: &Service,
    system: &Address,
    rent_cap: u64,
    relay: Option<NonZeroU64>,
) -> Result<(), ServiceError> {
    if rent_cap == 0 && relay.is_none() {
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
pub(super) async fn chain_time(service: &Service) -> Result<u64, ServiceError> {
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

pub(super) async fn account(service: &Service, address: &Address) -> Result<intents_planner::Account, ServiceError> {
    service
        .chain
        .accounts(&[*address], Freshness::Uncached)
        .await?
        .into_iter()
        .next()
        .flatten()
        .ok_or_else(|| refused("the on-chain account does not exist"))
}

/// The settings of the scope that governs a wallet: its own scope, or the scope that it follows.
pub(super) struct ScopePolicy {
    pub(super) governing: Address,
    pub(super) maximum_age: MessageAge,
    guards: Vec<GuardAccounts>,
}

pub(super) async fn scope_policy(
    service: &Service,
    address: Address,
    kind: ScopeKind,
    system: Address,
) -> Result<ScopePolicy, ServiceError> {
    let own = scope_account(service, &address, kind).await?;
    let follows = Scope::parse(&own.data).map_err(|error| refused(error.to_string()))?.header.follows();
    let governing = follows.unwrap_or(address);
    let account = match follows {
        Some(followed) => scope_account(service, &followed, ScopeKind::Shared).await?,
        None => own,
    };
    let scope = Scope::parse(&account.data).map_err(|error| refused(error.to_string()))?;
    let maximum_age =
        MessageAge::try_from(scope.header.maximum_age.get()).map_err(|error| refused(error.to_string()))?;
    let guards = scope.header.guards().map_err(|error| refused(error.to_string()))?;
    let guards: Result<Vec<_>, _> =
        guards.iter().map(|guard| GuardAccounts::derive(*guard, &governing, &system)).collect();

    Ok(ScopePolicy { governing, maximum_age, guards: guards.map_err(refused)? })
}

/// The registry account of a scope, or the reason it is not one.
pub(super) async fn scope_account(
    service: &Service,
    address: &Address,
    kind: ScopeKind,
) -> Result<intents_planner::Account, ServiceError> {
    let account = service
        .chain
        .accounts(&[*address], Freshness::Uncached)
        .await?
        .into_iter()
        .next()
        .flatten()
        .ok_or_else(|| refused(kind.missing()))?;
    if account.owner != REGISTRY_PROGRAM || Scope::parse(&account.data).is_err() {
        return Err(refused("the account is not a scope"));
    }

    Ok(account)
}

/// The permissionless instructions that a Migrate needs before it runs, and what each one does.
/// They have fixed content, so the signed text does not name them. `prepare` lists them in `alsoRuns`.
#[derive(Default)]
struct MigrationSetup {
    instructions: Vec<Instruction>,
    own_scope: bool,
    guard_counter: bool,
}

impl MigrationSetup {
    fn descriptions(&self) -> Vec<&'static str> {
        [
            (self.own_scope, "Creates the wallet's own scope with the registry defaults."),
            (self.guard_counter, "Registers the wallet with the guard of the shared scope."),
        ]
        .into_iter()
        .filter_map(|(runs, text)| runs.then_some(text))
        .collect()
    }
}

/// A Migrate moves the wallet to a scope that must exist, or the wallet cannot verify a text
/// afterwards. A missing own scope and a missing guard counter are created in the same transaction,
/// because anyone may create them and their content is fixed. A shared scope that is not a registry
/// scope is refused.
async fn migration_setup(
    service: &Service,
    wallet: &VectorWallet<'_>,
    plan: &PlanRequest,
) -> Result<MigrationSetup, ServiceError> {
    let migrations: Vec<_> =
        plan.intents.iter().filter(|intent| intent.interface.split('@').next() == Some(MIGRATE_INTERFACE)).collect();
    let [migration] = migrations.as_slice() else {
        return match migrations.is_empty() {
            true => Ok(MigrationSetup::default()),
            false => Err(refused("a flow holds at most one Migrate")),
        };
    };

    let fee_payer = plan
        .payers
        .as_ref()
        .and_then(|payers| payers.fee.as_deref())
        .ok_or_else(|| refused("a Migrate needs an external fee payer"))?;
    let payer = address(fee_payer)?;
    let system = wallet.addresses.system;
    let target = match migration.inputs.get("scope").filter(|scope| !scope.is_null()) {
        None => VectorScope::Own,
        Some(text) => {
            VectorScope::Shared(address(text.as_str().ok_or_else(|| refused("the scope is a base58 address"))?)?)
        }
    };
    if target == wallet.tail.scope {
        return Ok(MigrationSetup::default());
    }

    let scope = scope_address(&target, &system)?;
    match target {
        VectorScope::Own => {
            let held = service.chain.accounts(&[scope], Freshness::Uncached).await?.into_iter().next().flatten();
            match held {
                None => Ok(MigrationSetup {
                    instructions: vec![super::setup::own_scope_creation(payer, system)?],
                    own_scope: true,
                    guard_counter: false,
                }),
                Some(_) => scope_account(service, &scope, ScopeKind::Own).await.map(|_| MigrationSetup::default()),
            }
        }
        VectorScope::Shared(_) => {
            let policy = scope_policy(service, scope, ScopeKind::Shared, system).await?;
            let counters: Vec<Address> = policy.guards.iter().map(|guard| guard.counter).collect();
            let held = service.chain.accounts(&counters, Freshness::Uncached).await?;
            let missing = policy.guards.iter().zip(held).filter(|(_, held)| held.is_none());
            let instructions: Vec<Instruction> = missing
                .map(|(guard, _)| super::setup::guard_registration(payer, policy.governing, system, *guard))
                .collect();
            let guard_counter = !instructions.is_empty();

            Ok(MigrationSetup { instructions, own_scope: false, guard_counter })
        }
    }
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

    #[test]
    fn a_relayed_buffer_names_the_page_writer() {
        let (kora, writer, fee_payer) = (Address([1; 32]), Address([2; 32]), Address([3; 32]));

        assert_eq!(buffer_writer(Some(kora), Some(writer), fee_payer).ok(), Some(writer));
        assert_eq!(buffer_writer(None, None, fee_payer).ok(), Some(fee_payer));
    }

    #[test]
    fn a_relayed_buffer_without_a_writer_is_refused() {
        let refused = buffer_writer(Some(Address([1; 32])), None, Address([3; 32])).err().map(|error| error.message);

        assert!(refused.is_some_and(|message| message.ends_with("send it without the relay")));
    }

    #[test]
    fn the_relay_payer_cannot_write_the_buffer() {
        let kora = Address([1; 32]);

        assert!(buffer_writer(Some(kora), Some(kora), Address([3; 32])).is_err());
    }

    #[test]
    fn an_own_scope_derives_from_the_system_wallet_and_a_shared_scope_is_named() {
        let system = Address([5; 32]);
        let shared = Address([6; 32]);

        assert_eq!(scope_address(&VectorScope::Shared(shared), &system).ok(), Some(shared));
        assert_eq!(
            scope_address(&VectorScope::Own, &system).ok(),
            intents_registry_client::own_scope_address(&system).ok()
        );
        assert_ne!(scope_address(&VectorScope::Own, &system).ok(), scope_address(&VectorScope::Own, &shared).ok());
    }

    #[test]
    fn a_migration_setup_names_each_instruction_that_it_adds() {
        assert!(MigrationSetup::default().descriptions().is_empty());

        let both = MigrationSetup { instructions: Vec::new(), own_scope: true, guard_counter: true };

        assert_eq!(both.descriptions().len(), 2);
    }

    #[test]
    fn the_default_lifetime_is_two_minutes_within_the_scope_window() {
        let shortest = MessageAge::try_from(intents_vector_text::SHORTEST_MAXIMUM_SECONDS).ok();

        assert_eq!(default_lifetime(MessageAge::DEFAULT), 120);
        assert_eq!(shortest.map(default_lifetime), Some(90));
    }

    #[test]
    fn the_scope_kind_names_the_wallet_scope() {
        assert_eq!(json!(ScopeKind::of(&VectorScope::Own)), json!("own"));
        assert_eq!(json!(ScopeKind::of(&VectorScope::Shared(Address([1; 32])))), json!("shared"));
    }
}
