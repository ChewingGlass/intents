use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use intents_check_call::vector::{
    CallError, MessageAge, SignatureSlot, VectorPrograms, VectorTerms, VectorTransaction, VectorWallet,
    CLOCK_SKEW_SECONDS,
};
use intents_client::json::{base58, base64, from_base58};
use intents_client::message::{MessageVersion, WireMessage};
use intents_planner::{Account, Plan};
use intents_spec::Address;

use crate::builder_program::{BuilderFacts, BuilderProgram};
use crate::kora::SignaturePrice;
use crate::planning::{planned_until, rent_cap, PlanTerms, Planned, Planning};
use crate::registry::HeldBackVersion;
use crate::requests::plan::{JsonInteger, PlanOptions, PlanRequest};
use crate::requests::wire::WireAddress;
use crate::{ErrorCode, Service, ServiceError};

use super::before_text::BeforeText;
use super::chain_reads::{chain_unix_time, find_account, not_open, require_rent_funds};
use super::create::own_scope;
use super::guard_setup::{guard_setup, GuardSetup};
use super::refused;
use super::relay::relay_quote;
use super::scheme::Scheme;
use super::scope_policy::{scope_policy, ScopePolicy};
use super::slot::holds_inline_signature;
use super::state::{MigrationTarget, Pending};
use super::stranding::refuse_stranding;
use super::submit::submitted_transaction;

const MIGRATE_INTERFACE: &str = "solana.org/vector.migrate";
/// Starts the name of each interface and each implementation that the Vector account signs.
const VECTOR_ACCOUNT_OPS: &str = "solana.org/vector.";

/// The default time from the Clock to a text's end. The owner reads the text and approves it in a
/// wallet within this time.
const DEFAULT_LIFETIME_SECONDS: u64 = 120;

/// Bounds what a saved preview holds. A v0 transaction has no room to name more tables.
const MAX_LOOKUP_TABLES: usize = 32;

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

/// The text that the owner signs, and the unsigned v1 transaction in base64, with a zero blockhash,
/// that the wallet reviews it against. `chained` and `measuredMints` hold one list for each intent.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Prepared {
    #[serde(flatten)]
    shown: ShownIntents,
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
    /// Each newer version that the scope's minimum version age holds back.
    held_back: Vec<HeldBackVersion>,
    /// The implementation of each intent, such as `solana.org/system.token.transfer@1.0.0`, as
    /// the text names it.
    implementations: Vec<String>,
    /// The builder program of each intent that has one, once for each implementation.
    builders: Vec<StepBuilder>,
}

/// An implementation of the plan and the facts of its builder program.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct StepBuilder {
    implementation: String,
    builder: BuilderProgram,
}

/// The builder of each intent of `plan` that has one, read once for each implementation.
async fn step_builders(service: &Service, plan: &Plan) -> Vec<StepBuilder> {
    let facts = BuilderFacts { chain: &service.chain, builds: &service.verified_builds };
    let mut builders = Vec::new();
    for intent in &plan.intents {
        let Some(program) = intent.builder else { continue };
        let implementation = &intent.part.implementation;
        if builders.iter().any(|known: &StepBuilder| known.implementation == *implementation) {
            continue;
        }

        builders.push(StepBuilder { implementation: implementation.clone(), builder: facts.read(&program).await });
    }

    builders
}

/// The fields of the intents of the plan that a wallet shows beside the text.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShownIntents {
    display: String,
    /// The guarantees of each intent, in the order of the intents.
    guarantees: Vec<Vec<String>>,
    #[cfg_attr(test, ts(type = "{ name: string; kind: string; value: string }[]"))]
    kept_outputs: Vec<Value>,
    #[cfg_attr(
        test,
        ts(
            type = "{ input: string; from: { intent: number; output: string }; measurement: \"increase\" | \"field\"; spends: boolean; estimate: { amount: string; mint: string | null } }[][]"
        )
    )]
    chained: Vec<Value>,
    #[cfg_attr(test, ts(type = "{ output: string; mint: string }[][]"))]
    measured_mints: Vec<Value>,
}

fn sentences(list: Option<&Value>) -> Vec<String> {
    list.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

impl ShownIntents {
    fn of(plan: &Plan) -> Self {
        let shown: Vec<Value> = plan.intents.iter().map(intents_client::json::intent_json).collect();
        let field = |name: &str| shown.iter().filter_map(|intent| intent.get(name)).cloned().collect::<Vec<_>>();
        let list = |name: &str| field(name).iter().filter_map(Value::as_array).flatten().cloned().collect::<Vec<_>>();

        Self {
            display: field("display").iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; "),
            guarantees: shown.iter().map(|intent| sentences(intent.get("guarantees"))).collect(),
            kept_outputs: list("keptOutputs"),
            chained: field("chained"),
            measured_mints: field("measuredMints"),
        }
    }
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
    refuse_stranding(service, &request.plan, scope, wallet.addresses.system).await?;
    let migration = migration_target(&request.plan)?;
    let tables = request.tables()?;
    let signature_writer = request.signature_writer(scheme)?;
    let mut plan = request.plan;
    let rent = RentPayer::of(migration.as_ref(), wallet.addresses.system);
    let relay_price =
        configure(service, &mut plan, wallet.addresses.system, settings.maximum_age, request.relay, rent)?;
    // The label book belongs to the system wallet, which does not sign here.
    if vector_account_signs(&plan) {
        plan.labels = None;
    }

    let guards = guard_setup(service, &wallet, &plan, &settings, request.relay).await?;
    let now = chain_unix_time(service).await?;
    let send = TextSend { relay: request.relay, has_tables: !tables.is_empty(), signature_writer, relay_price };
    let draft = TextDraft {
        service,
        plan: &plan,
        wallet: &wallet,
        settings: &settings,
        guards: &guards,
        scheme,
        rent,
        send,
        now,
    };
    let (Text { planned, held_back, call }, before) = draft.text_or_setup().await?;

    let preview = base58(&intents_client::fresh_address());
    let builders = step_builders(service, &planned).await;

    // The unsigned transaction that a wallet reviews the text against. A zero blockhash cannot land.
    let unsigned =
        WireMessage::compile(&call.transaction, intents_client::Blockhash::default(), MessageVersion::V1, &[])?;
    let also_runs = guards.sentence().into_iter().chain(before.as_ref().map(BeforeText::sentence)).collect();
    let answer = Prepared {
        shown: ShownIntents::of(&planned),
        preview: preview.clone(),
        text: call.text.signed.clone(),
        message: base64(unsigned.bytes()),
        scheme,
        signer: scheme.key_text(&call.key),
        wallet: base58(&vector),
        system_wallet: base58(&wallet.addresses.system),
        also_runs,
        held_back,
        implementations: planned.intents.iter().map(|intent| intent.part.implementation.clone()).collect(),
        builders,
    };
    let verifier = wallet.verifier;
    let saved = Instant::now();
    let preamble = guards.instructions;
    let setup = before.map(|before| before.transactions).unwrap_or_default();
    let pending = Pending { call, relay: request.relay, verifier, vector, migration, preamble, setup, saved, tables };
    service.vector_wallets.save(preview, pending)?;

    Ok(answer)
}

/// How the text's transaction is sent, which sets its size and who pays it.
#[derive(Clone, Copy)]
struct TextSend {
    relay: bool,
    has_tables: bool,
    signature_writer: Option<Address>,
    relay_price: Option<SignaturePrice>,
}

/// What a text is planned from: the request after `configure`, and the wallet and its scope.
struct TextDraft<'d> {
    service: &'d Service,
    plan: &'d PlanRequest,
    wallet: &'d VectorWallet<'d>,
    settings: &'d ScopePolicy,
    guards: &'d GuardSetup,
    scheme: Scheme,
    rent: RentPayer,
    send: TextSend,
    now: u64,
}

/// A planned text and the Vector transaction that runs it.
struct Text {
    planned: Plan,
    held_back: Vec<HeldBackVersion>,
    call: VectorTransaction,
}

impl TextDraft<'_> {
    /// The text over the live chain. When it does not fit one transaction and a stake pool that it
    /// names needs its epoch update, the update lands first in transactions of its own, and the text
    /// is planned over the state after it.
    async fn text_or_setup(&self) -> Result<(Text, Option<BeforeText>), ServiceError> {
        let failed = match self.text(&[]).await {
            Ok(text) => return Ok((text, None)),
            Err(failed) if BeforeText::can_fix(&failed) => failed,
            Err(failed) => return Err(failed),
        };

        let payers = self.plan.payers.as_ref().and_then(|payers| payers.fee.as_deref());
        let fee_payer = payers.and_then(from_base58).ok_or_else(|| refused("the fee payer is a base58 address"))?;
        let Some(before) = BeforeText::pool_updates(self.service, self.plan, fee_payer).await? else {
            return Err(failed);
        };

        if self.send.relay {
            return Err(before.relay_refusal());
        }

        let before = before.with_state(self.service).await?;

        Ok((self.text(&before.state).await?, Some(before)))
    }

    async fn text(&self, projected: &[(Address, Account)]) -> Result<Text, ServiceError> {
        let service = self.service;
        let system = self.wallet.addresses.system;
        let issued_at = self.now.saturating_sub(CLOCK_SKEW_SECONDS);
        let relay_price = self.send.relay_price;
        let plan_terms = PlanTerms { expires_at: None, principal: Some(system), issued_at, relay_price };
        let planned = planned_text(service, self.plan, plan_terms, self.now, projected).await?;
        let Planned { plan: planned, relay_fee, held_back, .. } = planned;
        if runs_direct(&planned) {
            self.settings.check_direct_relay(relay_fee)?;
        }

        if let RentPayer::System(system) = self.rent {
            require_rent_funds(service, &system, rent_cap(&planned.transaction)?, relay_fee).await?;
        }

        let terms = VectorTerms {
            cluster: service.cluster,
            signature: SignatureSlot::Inline,
            issued_at,
            now: self.now,
            maximum_age: self.settings.maximum_age,
            relay_fee,
            lane: None,
        };
        let call = self.sized_call(&planned, terms)?;

        Ok(Text { planned, held_back, call })
    }

    /// The Vector transaction of `planned`, with the owner's signature in a buffer when an ML-DSA-44
    /// signature does not fit. A transaction without lookup tables must fit a v1 message.
    fn sized_call(&self, planned: &Plan, mut terms: VectorTerms) -> Result<VectorTransaction, ServiceError> {
        let TextSend { relay, has_tables, signature_writer, .. } = self.send;
        let call = vector_transaction(planned, self.wallet, &terms)?;
        let sized = submitted_transaction(&call.transaction, relay, &self.guards.instructions);
        if !has_tables {
            sized.check_fit()?;
        }

        if self.scheme != Scheme::MlDsa44 || holds_inline_signature(&sized, has_tables)? {
            return Ok(call);
        }

        let relay_payer = relay.then(|| relay_quote(self.service)).transpose()?.map(|quote| quote.payer);
        let writer = buffer_writer(relay_payer, signature_writer, call.transaction.fee_payer)?;
        terms.signature = SignatureSlot::Buffer { writer };

        Ok(vector_transaction(planned, self.wallet, &terms)?)
    }
}

impl Prepare {
    /// The lookup tables of a direct send. The relay takes none.
    fn tables(&self) -> Result<Vec<Address>, ServiceError> {
        if self.lookup_tables.len() > MAX_LOOKUP_TABLES {
            return Err(refused("a transaction names at most 32 address lookup tables"));
        }

        if self.relay && !self.lookup_tables.is_empty() {
            return Err(refused("the Vector relay takes a transaction without address lookup tables"));
        }

        Ok(self.lookup_tables.iter().map(|WireAddress(table)| *table).collect())
    }

    /// The page's writer of the signature buffer, which only a relayed ML-DSA-44 text names.
    fn signature_writer(&self, scheme: Scheme) -> Result<Option<Address>, ServiceError> {
        match (self.signature_writer, self.relay && scheme == Scheme::MlDsa44) {
            (Some(_), false) => Err(refused("signatureWriter applies to a relayed ML-DSA-44 owner only")),
            (writer, _) => Ok(writer.map(|WireAddress(writer)| writer)),
        }
    }
}

/// The checked plan of every intent of the request, as one `execute` that one text approves, over
/// the chain where each account of `projected` holds its state there.
async fn planned_text(
    service: &Service,
    plan: &PlanRequest,
    terms: PlanTerms,
    now: u64,
    projected: &[(Address, Account)],
) -> Result<Planned, ServiceError> {
    let lifetime = plan.options.as_ref().and_then(|options| options.valid_for_seconds.as_ref());
    let expires_at = lifetime.map(JsonInteger::number).transpose()?.and_then(|seconds| now.checked_add(seconds));
    let terms = PlanTerms { expires_at, ..terms };

    without_private_proof(planned_until(service, plan, None, terms, projected).await?)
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

impl RentPayer {
    fn of(migration: Option<&MigrationTarget>, system: Address) -> Self {
        match migration {
            Some(_) => Self::FeePayer,
            None => Self::System(system),
        }
    }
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

/// Kora pays the network fee of a relay, and the gateway admits no priority fee.
fn refuse_priority_fee(options: &PlanOptions) -> Result<(), ServiceError> {
    match options.priority_fee_lamports.as_ref().map(JsonInteger::number).transpose()? {
        None | Some(0) => Ok(()),
        Some(_) => Err(refused("a Vector relay pays no priority fee")),
    }
}

#[cfg(test)]
mod tests {
    use intents_planner::{ShieldedCall, ShieldedCircuit, ShieldedSpend};
    use intents_spec::wire::DocumentIdV1;
    use intents_spec::ShieldedProtocol;

    use super::*;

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
