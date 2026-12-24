use std::num::NonZeroU64;
use std::time::Instant;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use intents_chain::{Freshness, RecentBlockhash};
use intents_check_call::relay_payer::RELAY_BUDGET;
use intents_check_call::vector::{
    bind_message, derive_wallet, initialize_steps, CallError, GuardAccounts, MessageAge, SignatureSlot, VectorPrograms,
    VectorTerms, VectorTransaction, VectorWallet, CLOCK_SKEW_SECONDS,
};
use intents_client::json::{base58, base64, from_base58};
use intents_client::message::{LookupTable, MessageVersion, WireMessage};
use intents_engine::Rent;
use intents_planner::{with_decimals, Budget, Instruction, Plan, Transaction};
use intents_registry_client::own_scope_address;
use intents_spec::registry::scope::Scope;
use intents_spec::{Address, REGISTRY_PROGRAM};
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};

use crate::kora::SignaturePrice;
use crate::planning::{lookup_tables, planned_until, rent_cap, PlanTerms, Planned, Planning};
use crate::requests::plan::{JsonInteger, PlanOptions, PlanRequest};
use crate::requests::wire::WireAddress;
use crate::services::message_simulation::failed_run;
use crate::{ErrorCode, Service, ServiceError};

use super::buffer::SignatureBuffer;
use super::cancel::{read_lane, wallet_and_lane};
use super::known_guard::KnownGuard;
use super::refused;
use super::scheme::Scheme;
use super::slot::holds_inline_signature;
use super::state::{MigrationTarget, Pending};

const MIGRATE_INTERFACE: &str = "chewing.glass/vector.migrate";
/// Starts the name of each interface and each implementation that the Vector account signs.
const VECTOR_ACCOUNT_OPS: &str = "chewing.glass/vector.";
const FOLLOW_INTERFACE: &str = "chewing.glass/scope.follow";

/// The default time from the Clock to a text's end. The owner reads the text and approves it in a
/// wallet within this time.
const DEFAULT_LIFETIME_SECONDS: u64 = 120;

/// Bounds what a saved preview holds. A v0 transaction has no room to name more tables.
const MAX_LOOKUP_TABLES: usize = 32;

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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Prepare {
    wallet: WireAddress,
    plan: PlanRequest,
    #[serde(default)]
    relay: bool,
    #[serde(default)]
    lookup_tables: Vec<WireAddress>,
    /// The page's Ed25519 payer. It writes and funds the signature buffer of a relayed ML-DSA-44 text.
    #[serde(default)]
    signature_writer: Option<WireAddress>,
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

/// The text that the owner signs, and the unsigned v1 transaction in base64, with a zero blockhash,
/// that the wallet reviews it against. `chained` and `landedMints` hold one list for each intent.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Prepared {
    display: String,
    guarantees: Vec<String>,
    #[cfg_attr(test, ts(type = "{ name: string; kind: string; value: string }[]"))]
    kept_outputs: Vec<Value>,
    #[cfg_attr(
        test,
        ts(
            type = "{ input: string; from: { intent: number; output: string }; estimate: { amount: string; mint: string } }[][]"
        )
    )]
    chained: Vec<Value>,
    #[cfg_attr(test, ts(type = "{ output: string; mint: string }[][]"))]
    landed_mints: Vec<Value>,
    preview: String,
    text: String,
    message: String,
    scheme: Scheme,
    /// The owner's public key in the encoding of its scheme.
    signer: String,
    wallet: String,
    system_wallet: String,
    /// What the transaction also runs without the owner's signature, such as the registration with
    /// each guard of a followed scope.
    also_runs: Vec<String>,
}

pub(crate) async fn prepare(service: &Service, request: Prepare) -> Result<Prepared, ServiceError> {
    let WireAddress(vector) = request.wallet;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let account = find_account(service, &vector).await?.ok_or_else(not_open)?;
    let wallet = VectorWallet::read(programs, vector, account.owner, &account.data).map_err(refused)?;
    let scheme =
        Scheme::of_verifier(&programs, &wallet.verifier).ok_or_else(|| refused("unsupported Vector verifier"))?;
    let scope = own_scope(&wallet.addresses.system)?;
    let settings = scope_policy(service, scope, wallet.addresses.system).await?;
    let migration = migration_target(&request.plan)?;
    let mut plan = request.plan;
    let rent = match migration {
        Some(_) => RentPayer::FeePayer,
        None => RentPayer::System(wallet.addresses.system),
    };
    let relay_price =
        configure(service, &mut plan, wallet.addresses.system, settings.maximum_age, request.relay, rent)?;
    // The label book belongs to the system wallet, which does not sign here.
    if vector_account_signs(&plan) {
        plan.labels = None;
    }
    let preamble = follow_setup(service, &wallet, &plan, request.relay).await?;
    let now = chain_time(service).await?;
    let issued_at = now.saturating_sub(CLOCK_SKEW_SECONDS);
    let plan_terms = PlanTerms { expires_at: None, principal: Some(wallet.addresses.system), issued_at, relay_price };
    let Planned { plan: planned, relay_fee, .. } = planned_text(service, &plan, plan_terms, now).await?;
    if runs_direct(&planned) {
        settings.check_direct_relay(relay_fee)?;
    }

    if let RentPayer::System(system) = rent {
        require_rent_funds(service, &system, rent_cap(&planned.transaction)?, relay_fee).await?;
    }

    let signature_writer = request.signature_writer.map(|WireAddress(writer)| writer);
    if signature_writer.is_some() && !(request.relay && scheme == Scheme::MlDsa44) {
        return Err(refused("signatureWriter applies to a relayed ML-DSA-44 owner only"));
    }

    if request.lookup_tables.len() > MAX_LOOKUP_TABLES {
        return Err(refused("a transaction names at most 32 address lookup tables"));
    }

    let tables: Vec<Address> = request.lookup_tables.iter().map(|WireAddress(table)| *table).collect();
    if request.relay && !tables.is_empty() {
        return Err(refused("the Vector relay takes a transaction without address lookup tables"));
    }

    let mut terms = VectorTerms {
        cluster: service.cluster,
        signature: SignatureSlot::Inline,
        issued_at,
        now,
        maximum_age: settings.maximum_age,
        relay_fee,
        lane: None,
    };
    let mut call = vector_transaction(&planned, &wallet, &terms)?;
    if scheme == Scheme::MlDsa44 {
        let sized = submitted_transaction(&call.transaction, request.relay, &preamble);
        if !holds_inline_signature(&sized, !tables.is_empty())? {
            let relay_payer = request.relay.then(|| relay_quote(service)).transpose()?.map(|quote| quote.payer);
            let writer = buffer_writer(relay_payer, signature_writer, call.transaction.fee_payer)?;
            terms.signature = SignatureSlot::Buffer { writer };
            call = vector_transaction(&planned, &wallet, &terms)?;
        }
    }

    let preview = base58(&intents_client::fresh_address());

    // The unsigned transaction that a wallet reviews the text against. A zero blockhash cannot land.
    let unsigned =
        WireMessage::compile(&call.transaction, intents_client::Blockhash::default(), MessageVersion::V1, &[])?;
    let shown: Vec<Value> = planned.intents.iter().map(intents_client::json::intent_json).collect();
    let field = |name: &str| shown.iter().filter_map(|intent| intent.get(name)).cloned().collect::<Vec<_>>();
    let list = |name: &str| field(name).iter().filter_map(Value::as_array).flatten().cloned().collect::<Vec<_>>();
    let answer = Prepared {
        display: field("display").iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; "),
        guarantees: list("guarantees").iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        kept_outputs: list("keptOutputs"),
        chained: field("chained"),
        landed_mints: field("landedMints"),
        preview: preview.clone(),
        text: call.text.signed.clone(),
        message: base64(unsigned.bytes()),
        scheme,
        signer: scheme.key_text(&call.key),
        wallet: base58(&vector),
        system_wallet: base58(&wallet.addresses.system),
        also_runs: match preamble.is_empty() {
            true => Vec::new(),
            false => vec!["Registers the wallet with each guard of the followed scope.".to_owned()],
        },
    };
    let pending = Pending {
        call,
        relay: request.relay,
        verifier: wallet.verifier,
        vector,
        migration,
        preamble,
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

    without_private_proof(planned_until(service, plan, None, PlanTerms { expires_at, ..terms }).await?)
}

/// The spender's wallet builds the proof of a shielded step, and a Vector preview takes no proof.
fn without_private_proof(planning: Planning) -> Result<Planned, ServiceError> {
    match planning {
        Planning::Planned(planned) => Ok(*planned),
        Planning::Build(_) => Err(ServiceError::refused(
            ErrorCode::PrivateNotSupported,
            "A bunker cannot shield, unshield or pay privately yet. The action needs a private proof, and a bunker cannot build one.",
        )),
    }
}

/// The plan as a Vector transaction: a `runs: direct` intent as its built instructions, and any
/// other plan as its `execute`.
fn vector_transaction(
    plan: &Plan,
    wallet: &VectorWallet<'_>,
    terms: &VectorTerms,
) -> Result<VectorTransaction, CallError> {
    match runs_direct(plan) {
        true => VectorTransaction::direct(plan, wallet, terms),
        false => VectorTransaction::execute(plan, wallet, terms),
    }
}

fn runs_direct(plan: &Plan) -> bool {
    plan.intents.iter().any(|intent| intent.direct.is_some())
}

/// What a submit answers. A relayed text with no new key and an inline signature lands at once. Any
/// other text answers `messageBytes`, which the fee payer signs and sends.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Submitted {
    Landed {
        signature: String,
    },
    Sign {
        #[serde(flatten)]
        message: SubmittedMessageBytes,
    },
    /// An ML-DSA-44 signature that does not fit inline goes in a buffer. The fill messages land
    /// before `messageBytes`, and the close message lands after it.
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(test, ts(optional_fields))]
    Buffered {
        #[serde(flatten)]
        message: SubmittedMessageBytes,
        signature_buffer_messages: Vec<String>,
        close_message_bytes: String,
        /// The writer of the buffer of a relayed text, which the relay request names again.
        #[serde(skip_serializing_if = "Option::is_none")]
        signature_writer: Option<String>,
    },
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubmittedMessageBytes {
    message_bytes: String,
    last_valid_block_height: u64,
    /// The keys of new accounts that sign beside the fee payer, after the page approves the message.
    co_signers: Vec<String>,
}

pub(crate) async fn submit(service: &Service, request: Submit) -> Result<Submitted, ServiceError> {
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
        return Err(not_open());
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

    // The owner's wallet pays for a direct send, and its RPC states a refusal as a code. A Verify
    // that reads a signature buffer fails until the page writes the buffer.
    if !pending.relay && pending.call.signature == SignatureSlot::Inline {
        if let Some(failed) = failed_run(service, &message, &tables).await {
            return Err(failed.into());
        }
    }

    if let Some(target) = pending.migration {
        service.vector_wallets.claim_migration(target, pending.vector);
    }

    // A new key or a signature buffer needs the page's steps first, so that relay goes to
    // `POST /v1/vector-wallets/relay`.
    if pending.relay && pending.call.new_signers.is_empty() && pending.call.signature == SignatureSlot::Inline {
        return Ok(Submitted::Landed { signature: submitted.relay(service, &message, programs).await? });
    }

    let message = SubmittedMessageBytes {
        message_bytes: base64(message.bytes()),
        last_valid_block_height: recent.last_valid_block_height,
        co_signers: pending.call.new_signers.iter().map(base58).collect(),
    };
    let SignatureSlot::Buffer { writer } = pending.call.signature else {
        return Ok(Submitted::Sign { message });
    };

    let buffer = buffer_messages(service, &pending, writer, &signature, &recent).await?;

    Ok(Submitted::Buffered {
        message,
        signature_buffer_messages: buffer.fill,
        close_message_bytes: buffer.close,
        signature_writer: pending.relay.then(|| base58(&writer)),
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
        (Some(_), None) => Err(ServiceError::refused(
            ErrorCode::RelayUnavailable,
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

/// Checks the signature over the previewed text, raw or in its envelope, before the service builds a
/// transaction for it. The check is the one that the verifier of the scheme runs.
fn check_signature(scheme: Scheme, pending: &Pending, message: &[u8], signature: &[u8]) -> Result<(), ServiceError> {
    scheme
        .owner()
        .verify(&pending.call.key, message, signature)
        .map_err(|_| refused("the signature does not match the Vector preview"))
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

/// Whether the Vector account signs the plan, and not its system wallet.
fn vector_account_signs(plan: &PlanRequest) -> bool {
    plan.intents.iter().any(|intent| {
        intent.interface.starts_with(VECTOR_ACCOUNT_OPS)
            || intent.implementation.as_ref().is_some_and(|name| name.starts_with(VECTOR_ACCOUNT_OPS))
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
) -> Result<Option<SignaturePrice>, ServiceError> {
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
        return Ok(Some(quote.per_signature));
    }

    if payers.fee.is_none() {
        return Err(refused("a Vector wallet needs an external fee payer"));
    }

    Ok(None)
}

/// The relay's price in SOL and the fee payer that receives it.
pub(super) struct RelayQuote {
    pub(super) per_signature: SignaturePrice,
    pub(super) payer: Address,
}

/// The configured quote. A Vector relay takes SOL, paid to its own fee payer.
pub(super) fn relay_quote(service: &Service) -> Result<RelayQuote, ServiceError> {
    let relay = service.relay.as_ref().ok_or_else(|| refused("no local Kora is configured"))?;
    let price = relay.price();
    if price.mint != Address::default() || price.recipient != relay.payer() {
        return Err(refused("a Vector relay quotes SOL to its own fee payer"));
    }

    Ok(RelayQuote { per_signature: price.per_signature, payer: relay.payer() })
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
    let bytes = clock_field(service, 32..40).await?;

    u64::try_from(i64::from_le_bytes(bytes)).map_err(|_| refused("the Clock sysvar time is invalid"))
}

/// The chain's current slot, from the Clock sysvar.
pub(super) async fn chain_slot(service: &Service) -> Result<u64, ServiceError> {
    Ok(u64::from_le_bytes(clock_field(service, 0..8).await?))
}

/// The eight bytes at `range` of the live Clock sysvar.
async fn clock_field(service: &Service, range: core::ops::Range<usize>) -> Result<[u8; 8], ServiceError> {
    let clock =
        Address(solana_address::Address::from_str_const("SysvarC1ock11111111111111111111111111111111").to_bytes());
    let accounts = service.chain.accounts(&[clock], Freshness::Live).await?;
    let bytes = accounts
        .first()
        .and_then(Option::as_ref)
        .and_then(|clock| clock.data.get(range))
        .and_then(|bytes| bytes.first_chunk::<8>())
        .ok_or_else(|| refused("the Clock sysvar is invalid"))?;

    Ok(*bytes)
}

pub(super) async fn account(service: &Service, address: &Address) -> Result<intents_planner::Account, ServiceError> {
    find_account(service, address).await?.ok_or_else(|| refused("the on-chain account does not exist"))
}

async fn find_account(service: &Service, address: &Address) -> Result<Option<intents_planner::Account>, ServiceError> {
    Ok(service.chain.accounts(&[*address], Freshness::Uncached).await?.into_iter().next().flatten())
}

/// The refusal of a Vector account that the chain does not hold. A closed account keeps its address
/// and the funds of its system wallet.
pub(super) fn not_open() -> ServiceError {
    refused("the Vector account is not open; its owner can open it at the same address and reach its funds")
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
    system: Address,
) -> Result<ScopePolicy, ServiceError> {
    let own = scope_account(service, &address).await?;
    let follows = Scope::parse(&own.data).map_err(|error| refused(error.to_string()))?.header.follows();
    let governing = follows.unwrap_or(address);
    let account = match follows {
        Some(followed) => scope_account(service, &followed).await?,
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

impl ScopePolicy {
    /// No guard hook runs for a direct op, so `check_direct_v1` refuses its relay fee under a guard.
    fn check_direct_relay(&self, fee: Option<NonZeroU64>) -> Result<(), ServiceError> {
        match fee.is_some() && !self.guards.is_empty() {
            true => Err(ServiceError::refused(
                ErrorCode::RelayUnavailable,
                "the guards of the wallet's scope cannot count the relay fee of this intent, so the owner's own payer must pay the network fee; send it without the relay",
            )),
            false => Ok(()),
        }
    }

    /// The guards of the scope, or a refusal when one of them is not the scope guard.
    fn known_guards(&self) -> Result<Vec<KnownGuard>, ServiceError> {
        self.guards.iter().map(|guard| KnownGuard::try_from(*guard)).collect()
    }

    /// The registration of `system` with each of `guards`, which `payer` pays.
    fn registrations(&self, guards: &[KnownGuard], payer: Address, system: Address) -> Vec<Instruction> {
        guards.iter().map(|guard| super::setup::guard_registration(payer, self.governing, system, *guard)).collect()
    }
}

/// The registry account of a scope, or the reason it is not one.
pub(super) async fn scope_account(
    service: &Service,
    address: &Address,
) -> Result<intents_planner::Account, ServiceError> {
    let account = service
        .chain
        .accounts(&[*address], Freshness::Uncached)
        .await?
        .into_iter()
        .next()
        .flatten()
        .ok_or_else(|| refused(format!("the scope {} does not exist", base58(address))))?;
    if account.owner != REGISTRY_PROGRAM || Scope::parse(&account.data).is_err() {
        return Err(refused("the account is not a scope"));
    }

    Ok(account)
}

/// The registration with each guard of a followed scope that the wallet does not have yet. The
/// wallet's next text needs them. Anyone may register, and the content is fixed, so the signed text
/// does not name them. The fee payer pays them, so a relayed follow that needs one is refused.
async fn follow_setup(
    service: &Service,
    wallet: &VectorWallet<'_>,
    plan: &PlanRequest,
    relay: bool,
) -> Result<Vec<Instruction>, ServiceError> {
    let follows: Vec<&Value> = plan
        .intents
        .iter()
        .filter(|intent| intent.interface.split('@').next() == Some(FOLLOW_INTERFACE))
        .filter_map(|intent| intent.inputs.get("follows").filter(|scope| !scope.is_null()))
        .collect();
    let [follows] = follows.as_slice() else {
        return match follows.is_empty() {
            true => Ok(Vec::new()),
            false => Err(refused("a text follows at most one scope")),
        };
    };

    let scope =
        follows.as_str().and_then(from_base58).ok_or_else(|| refused("the followed scope is a base58 address"))?;
    let system = wallet.addresses.system;
    let policy = scope_policy(service, scope, system).await?;
    let guards = policy.known_guards()?;
    let counters: Vec<Address> = guards.iter().map(|guard| guard.accounts().counter).collect();
    let held = service.chain.accounts(&counters, Freshness::Uncached).await?;
    let missing: Vec<KnownGuard> =
        guards.into_iter().zip(held).filter(|(_, held)| held.is_none()).map(|(guard, _)| guard).collect();
    if missing.is_empty() {
        return Ok(Vec::new());
    }

    let payer = plan.payers.as_ref().and_then(|payers| payers.fee.as_deref()).filter(|_| !relay);
    let payer = payer.ok_or_else(|| {
        ServiceError::refused(
            ErrorCode::RelayUnavailable,
            "the guard registration of a follow needs a fee payer; send it without the relay",
        )
    })?;

    let payer = from_base58(payer).ok_or_else(|| refused("the fee payer is a base58 address"))?;

    Ok(policy.registrations(&missing, payer, system))
}

#[cfg(test)]
mod tests {
    use intents_planner::{ShieldedCall, ShieldedCircuit, ShieldedSpend};
    use intents_spec::wire::DocumentIdV1;
    use intents_spec::ShieldedProtocol;

    use super::*;
    use crate::program_errors::SCOPE_GUARD;

    #[test]
    fn a_shielded_step_is_refused_in_plain_words() {
        let circuit = ShieldedCircuit {
            id: DocumentIdV1::default(),
            name: "privacyRings.confidential".to_owned(),
            proving_keys: [3; 32],
        };
        let spend = ShieldedSpend {
            protocol: ShieldedProtocol::PrivacyRings,
            circuit,
            spender: Address([4; 32]),
            notes: Vec::new(),
            deposits: Vec::new(),
            withdrawals: Vec::new(),
        };
        let call = ShieldedCall {
            pool: Address([5; 32]),
            spend,
            fee_payer: Address([6; 32]),
            rent_payer: Address([6; 32]),
            priority_fee_lamports: 0,
        };

        let refused = without_private_proof(Planning::Build(Box::new(call))).err();

        assert_eq!(refused.as_ref().map(|error| error.code), Some(ErrorCode::PrivateNotSupported));
        assert!(refused.is_some_and(|error| error.message.starts_with("A bunker cannot shield, unshield or pay")));
    }

    fn options(priority_fee_lamports: Option<JsonInteger>) -> PlanOptions {
        PlanOptions { priority_fee_lamports, ..PlanOptions::default() }
    }

    fn policy_of(guard_programs: &[Address]) -> ScopePolicy {
        let guard = |program: &Address| GuardAccounts {
            program: *program,
            config: Address([5; 32]),
            counter: Address([6; 32]),
        };

        ScopePolicy {
            governing: Address([4; 32]),
            maximum_age: MessageAge::DEFAULT,
            guards: guard_programs.iter().map(guard).collect(),
        }
    }

    #[test]
    fn a_registration_names_the_scope_guard() {
        let (payer, system) = (Address([1; 32]), Address([2; 32]));
        let policy = policy_of(&[SCOPE_GUARD]);
        let registrations = policy.registrations(&policy.known_guards().unwrap(), payer, system);

        assert_eq!(registrations.iter().map(|built| built.program).collect::<Vec<_>>(), [SCOPE_GUARD]);
    }

    #[test]
    fn a_scope_with_another_guard_program_is_refused() {
        let hostile = Address([9; 32]);
        let refused = policy_of(&[SCOPE_GUARD, hostile]).known_guards().err().map(|error| error.message);

        assert_eq!(refused, Some(format!("the scope names the unknown guard program {}", base58(&hostile))));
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
    fn a_guarded_scope_refuses_the_relay_of_a_direct_op() {
        let guard = GuardAccounts { program: Address([1; 32]), config: Address([2; 32]), counter: Address([3; 32]) };
        let policy = |guards| ScopePolicy { governing: Address([4; 32]), maximum_age: MessageAge::DEFAULT, guards };
        let fee = NonZeroU64::new(5_000);
        let refused = policy(vec![guard]).check_direct_relay(fee).err();

        assert_eq!(refused.map(|error| error.code), Some(ErrorCode::RelayUnavailable));
        assert!(policy(vec![guard]).check_direct_relay(None).is_ok());
        assert!(policy(Vec::new()).check_direct_relay(fee).is_ok());
    }

    #[test]
    fn a_relayed_buffer_names_the_page_writer() {
        let (kora, writer, fee_payer) = (Address([1; 32]), Address([2; 32]), Address([3; 32]));

        assert_eq!(buffer_writer(Some(kora), Some(writer), fee_payer).ok(), Some(writer));
        assert_eq!(buffer_writer(None, None, fee_payer).ok(), Some(fee_payer));
    }

    #[test]
    fn a_relayed_buffer_without_a_writer_is_refused() {
        let refused = buffer_writer(Some(Address([1; 32])), None, Address([3; 32])).err();

        assert_eq!(refused.map(|error| error.code), Some(ErrorCode::RelayUnavailable));
    }

    #[test]
    fn the_relay_payer_cannot_write_the_buffer() {
        let kora = Address([1; 32]);

        assert!(buffer_writer(Some(kora), Some(kora), Address([3; 32])).is_err());
    }

    #[test]
    fn the_default_lifetime_is_two_minutes_within_the_scope_window() {
        let shortest = MessageAge::try_from(intents_vector_text::SHORTEST_MAXIMUM_SECONDS).ok();

        assert_eq!(default_lifetime(MessageAge::DEFAULT), 120);
        assert_eq!(shortest.map(default_lifetime), Some(90));
    }
}
