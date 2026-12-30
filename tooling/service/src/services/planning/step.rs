use std::collections::HashSet;
use std::num::NonZeroU64;

use super::execution::{plan, Answered};
use super::inputs::{PlanTerms, PlannerInputs};
use super::references::references;
use crate::error::UsedDocuments;
use crate::registry::{catalog, HeldBackVersion, IntentReference, Registry, WalletAge};
use crate::requests::plan::PlanRequest as ApiPlanRequest;
use crate::stored_executes::{add_stored_executes, take_stored_executes, FoundExecute};
use crate::{ErrorCode, Service, ServiceError};
use intents_client::{instructions_only, json as plan_json, prepared};
use intents_compiler::{CompiledPlan, Id, PlanOutput};
use intents_engine::{EngineError, Recipe, SignerKind};
use intents_planner::{Account, Estimates, Payers, Plan, PlanError, RemoteAnswer, ShieldedCall};
use intents_spec::invocation::execute_args::ExecuteArgsView;
use intents_spec::{Address, EXECUTE};
use serde_json::Value;

/// A plan request as `DESIGN.md`, section 4.1, writes it. The documents come from the registry.
/// With `tamper`, the transaction differs from the plan, as [`tamper_with`] says. A request for the
/// instructions alone reads no blockhash.
pub async fn prepare(service: &Service, request: &ApiPlanRequest, tamper: bool) -> Result<Value, ServiceError> {
    match (StepContext { service, tamper }).prepare(StepInput { request, built: None }).await? {
        Prepared::Step(step) => Ok(step.json),
        Prepared::Build(_) => Err(needs_build()),
    }
}

/// A step's plan, or the shielded spend that the caller must build before the step can plan.
pub(crate) enum Prepared {
    Step(PreparedStep),
    Build(Box<ShieldedCall>),
}

/// A plan as JSON, and what planning it fixed.
pub(crate) struct PreparedStep {
    pub json: Value,
    pub facts: StepFacts,
}

/// What a step's plan fixes, which `progress` keeps.
#[derive(Default)]
pub(crate) struct StepFacts {
    /// The last block height at which the step's transaction can land. A plan of instructions alone
    /// has none.
    pub last_valid_block_height: Option<u64>,
}

/// Plans one step. A shielded step plans only with `built`, the spend that the caller's wallet
/// built, because the service holds no key and asks no key holder.
pub(crate) struct StepContext<'s> {
    pub service: &'s Service,
    pub tamper: bool,
}

pub(crate) struct StepInput<'r> {
    pub request: &'r ApiPlanRequest,
    pub built: Option<RemoteAnswer>,
}

impl StepContext<'_> {
    pub(crate) async fn prepare(&self, input: StepInput<'_>) -> Result<Prepared, ServiceError> {
        let StepInput { request, built } = input;
        let service = self.service;
        let Planned { mut plan, output, found_executes, held_back, .. } = match planned(service, request, built).await?
        {
            Planning::Planned(planned) => *planned,
            Planning::Build(call) => return Ok(Prepared::Build(call)),
        };

        if self.tamper {
            tamper_with(&mut plan)?;
        }

        let (prepared, expiry) = match output {
            PlanOutput::Instructions => (instructions_only(plan)?, None),
            PlanOutput::Transaction => {
                let recent = service.chain.latest_blockhash().await?;

                (
                    prepared(plan, recent.blockhash, recent.last_valid_block_height)?,
                    Some(recent.last_valid_block_height),
                )
            }
        };

        let facts = StepFacts { last_valid_block_height: expiry };
        let mut json = plan_json::plan(&prepared, request.value()?);
        with_found_executes(&mut json, found_executes);
        if let (Value::Object(fields), false) = (&mut json, held_back.is_empty()) {
            fields.insert("heldBack".to_owned(), serde_json::json!(held_back));
        }

        Ok(Prepared::Step(PreparedStep { json, facts }))
    }
}

/// Shows the stored `execute`s that the service found as `foundStoredExecutes` of their intent.
fn with_found_executes(plan: &mut Value, found_executes: Vec<Vec<FoundExecute>>) {
    let intents = plan.get_mut("intents").and_then(Value::as_array_mut).into_iter().flatten();

    intents.zip(found_executes).for_each(|(intent, found)| {
        if let Some(intent) = intent.as_object_mut().filter(|_| !found.is_empty()) {
            let found = found.into_iter().map(FoundExecute::json).collect();
            intent.insert("foundStoredExecutes".to_owned(), found);
        }
    });
}

pub(crate) struct Planned {
    pub plan: Plan,
    pub output: PlanOutput,
    /// The relay price for each signature that the plan's message needs.
    pub relay_fee: Option<NonZeroU64>,
    /// The stored `execute`s that the service found for each intent, which the request did not hold.
    found_executes: Vec<Vec<FoundExecute>>,
    /// Each newer version that the declared principal's minimum version age holds back.
    pub held_back: Vec<HeldBackVersion>,
}

/// A plan, or the shielded spend that the planner waits for.
pub(crate) enum Planning {
    Planned(Box<Planned>),
    Build(Box<ShieldedCall>),
}

pub(super) fn needs_build() -> ServiceError {
    ServiceError::refused(
        ErrorCode::NeedsBuild,
        "the request holds a shielded step, which the spender's wallet builds. Run it with POST /v1/intents.",
    )
}

/// Checks the request itself: its inputs compile, and each implementation's `applies` checks that
/// need no account hold.
pub async fn check_request(service: &Service, request: &ApiPlanRequest) -> Result<(), ServiceError> {
    let request = request.value()?;
    let references = references(&request)?;
    let documents = Registry { chain: &service.chain }.intent_documents(&references, WalletAge::NONE).await?;
    let catalog = catalog(documents.iter().flat_map(|intent| [&intent.interface, &intent.implementation]))?;
    let mut request = request.clone();
    take_stored_executes(&mut request)?;
    let mut request = crate::amounts::in_base_units(&service.chain, &catalog, &request, None).await?;
    set_stated_signers(&catalog, &mut request)?;
    let text = request.to_string();
    let compiled = catalog.compile_plan(&text).map_err(|report| ServiceError::compile(&report, &text))?;

    for recipe in recipes(&compiled) {
        if let Some(refusal) = crate::destinations::refusal(&service.chain, &recipe?).await? {
            return Err(ServiceError::refused(ErrorCode::DestinationCannotSpend, refusal.message));
        }
    }

    Ok(())
}

fn recipes<'c>(compiled: &'c CompiledPlan<'_>) -> impl Iterator<Item = Result<Recipe<'c>, ServiceError>> {
    let payers = Payers { fee: &compiled.payers.fee, rent: &compiled.payers.rent };

    compiled.intents.iter().map(move |intent| {
        Recipe::parse(&intent.interface.bytes, &intent.implementation.bytes, &intent.bytes, payers)
            .map_err(does_not_apply)
    })
}

fn does_not_apply(error: EngineError) -> ServiceError {
    ServiceError::refused(ErrorCode::DoesNotApply, format!("the implementation refuses the intent: {error}"))
}

/// The accounts that the intents create at a new key. Each key signs the message once.
fn new_accounts(compiled: &CompiledPlan<'_>) -> Result<HashSet<Address>, ServiceError> {
    recipes(compiled).try_fold(HashSet::new(), |mut accounts, recipe| {
        let recipe = recipe?;
        let signers = recipe.present_signers().map_err(does_not_apply)?;
        for signer in signers {
            let signer = signer.map_err(does_not_apply)?;
            if signer.kind == SignerKind::NewAccount {
                accounts.insert(signer.address);
            }
        }

        Ok(accounts)
    })
}

/// Plans `text` with the registry's documents. A remote call or a shielded spend takes `answer`
/// when it is set.
pub(super) async fn planned(
    service: &Service,
    request: &ApiPlanRequest,
    answer: Option<RemoteAnswer>,
) -> Result<Planning, ServiceError> {
    planned_until(service, request, answer, PlanTerms::default(), &[]).await
}

/// As [`planned`], with the terms that a signed text states beside its intents, over the chain where
/// each account of `projected` holds its state there.
pub(crate) async fn planned_until(
    service: &Service,
    request: &ApiPlanRequest,
    answer: Option<RemoteAnswer>,
    terms: PlanTerms,
    projected: &[(Address, Account)],
) -> Result<Planning, ServiceError> {
    let display_lists = request.display_lists.clone();
    let mut request = request.value()?;
    let found_executes = add_stored_executes(service, &mut request).await?;
    let registry = Registry { chain: &service.chain };
    let references = references(&request)?;
    let age = match terms.principal {
        Some(principal) => registry.version_age(&principal).await?,
        None => WalletAge::NONE,
    };
    let documents = registry.intent_documents(&references, age).await?;
    let held_back = documents.iter().flat_map(|intent| intent.held_back.iter().cloned()).collect();
    let stored = take_stored_executes(&mut request)?;
    let catalog = catalog(documents.iter().flat_map(|intent| [&intent.interface, &intent.implementation]))?;
    let mut request = crate::amounts::in_base_units(&service.chain, &catalog, &request, None).await?;
    set_stated_signers(&catalog, &mut request)?;
    let text = request.to_string();
    let compiled = catalog.compile_plan(&text).map_err(|report| ServiceError::compile(&report, &text))?;
    let display_names = crate::labels::display_names(service, &display_lists).await?;
    // The text prints the fee, so the count of signatures is final before the plan.
    let relay_fee = terms.relay_price.map(|price| price.fee(new_accounts(&compiled)?.len())).transpose()?;
    let inputs = PlannerInputs {
        compiled: &compiled,
        stored: &stored,
        display_names: &display_names,
        terms,
        relay_fee,
        estimates: Estimates::default(),
    };
    let plan_request = inputs.request();

    let answered = plan(service, &plan_request, answer, projected)
        .await
        .map_err(|refusal| refusal.naming_scope_of(&used_documents(&references)).with_slot_time(age.slot_time))?;

    Ok(match answered {
        Answered::Plan(plan) => {
            let planned = Planned { plan: *plan, output: compiled.output, relay_fee, found_executes, held_back };

            Planning::Planned(Box::new(planned))
        }
        Answered::Build(call) => Planning::Build(call),
    })
}

/// The interface and the implementation of each intent of the request once, with the intents inside
/// other intents.
fn used_documents(references: &[IntentReference]) -> UsedDocuments {
    let once = |ids: &mut dyn Iterator<Item = &Id>| {
        let mut seen = HashSet::new();

        ids.filter(|id| seen.insert(id.to_string())).cloned().collect()
    };

    UsedDocuments {
        interfaces: once(&mut references.iter().map(|reference| &reference.interface.id)),
        implementations: once(&mut references.iter().map(|reference| &reference.implementation.id)),
    }
}

/// Sets each stated signer that the request leaves out to the address that the implementation
/// declares, so the person never names one (`intents_client::set_stated_signers`).
fn set_stated_signers(catalog: &intents_compiler::Catalog, request: &mut Value) -> Result<(), ServiceError> {
    intents_client::set_stated_signers(catalog, request)
        .map_err(|reason| ServiceError::refused(ErrorCode::NewAccount, reason))
}

/// Changes the last byte of what the first step runs: its supplied instructions, or its intent when
/// `execute` builds them. The arguments still decode, so the check that refuses the step is the one
/// that reads the byte.
fn tamper_with(plan: &mut Plan) -> Result<(), ServiceError> {
    let first_built = plan.intents.first().map(|intent| intent.span.start);
    let Some(instruction) = first_built.and_then(|position| plan.transaction.instructions.get_mut(position)) else {
        return Ok(());
    };

    let Some(data) = instruction.data.strip_prefix(&EXECUTE[..]) else { return Ok(()) };
    let mut args = ExecuteArgsView::parse(data).map_err(PlanError::from)?;
    let Some(step) = args.steps.first_mut() else { return Ok(()) };
    let changed = if step.supplied.is_empty() { &mut step.intent } else { &mut step.supplied };
    let bytes = last_byte_changed(changed);
    *changed = &bytes;

    instruction.data = args.instruction_data().map_err(PlanError::from)?;

    Ok(())
}

fn last_byte_changed(bytes: &[u8]) -> Vec<u8> {
    let last = bytes.len().saturating_sub(1);

    bytes.iter().enumerate().map(|(at, byte)| byte.wrapping_add(u8::from(at == last))).collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use intents_client::json::base58;
    use intents_compiler::Catalog;
    use intents_registry_client::organization_address;
    use serde_json::json;

    use super::*;

    const CREATOR: Address = Address([1; 32]);
    const MINT: Address = Address([2; 32]);

    fn token_create() -> Value {
        json!({
            "spec": "intents@1",
            "kind": "plan",
            "payers": { "fee": base58(&CREATOR) },
            "intents": [{
                "interface": "solana.org/token.create@^3",
                "implementation": "solana.org/token2022.create@^3",
                "inputs": {
                    "creator": base58(&CREATOR),
                    "mint": base58(&MINT),
                    "name": "Glass Coin",
                    "symbol": "GLS",
                    "uri": "https://example.com/glass.json",
                    "supply": "1000",
                    "mintRent": "1500000",
                    "maxCost": "2000000",
                },
            }],
        })
    }

    /// The relay fee counts the new mint's signature and not the creator's, which Vector supplies.
    #[test]
    fn a_token_create_has_one_new_account() {
        let definitions = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/solana.org/compiled"));
        let read = |path: &str| std::fs::read_to_string(definitions.join(path)).unwrap();
        let mut catalog = Catalog::default()
            .with_publisher("solana.org", organization_address("solana.org").unwrap())
            .compile_read_interfaces(&definitions.join("interfaces"))
            .compile_read_implementations(&definitions.join("implementations"));
        catalog.compile_interface(&read("interfaces/token/create.json")).unwrap();
        catalog.compile_implementation(&read("implementations/token2022/create.json")).unwrap();
        let text = token_create().to_string();
        let compiled = catalog.compile_plan(&text).unwrap();

        assert_eq!(new_accounts(&compiled).ok(), Some(HashSet::from([MINT])));
    }
}
