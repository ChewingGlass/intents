use super::execution::{plan, Answered};
use super::inputs::{PlanTerms, PlannerInputs};
use super::references::references;
use crate::registry::{catalog, Registry};
use crate::requests::plan::PlanRequest as ApiPlanRequest;
use crate::stored_executes::{add_stored_executes, take_stored_executes, FoundExecute};
use crate::{Service, ServiceError};
use intents_client::{instructions_only, json as plan_json, prepared};
use intents_compiler::PlanOutput;
use intents_planner::{Estimates, Payers, Plan, PlanError, RemoteAnswer, ShieldedCall};
use intents_spec::invocation::execute_args::ExecuteArgsView;
use intents_spec::EXECUTE;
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
        let Planned { mut plan, output, found_executes } = match planned(service, request, built).await? {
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
    /// The stored `execute`s that the service found for each intent, which the request did not hold.
    found_executes: Vec<Vec<FoundExecute>>,
}

/// A plan, or the shielded spend that the planner waits for.
pub(crate) enum Planning {
    Planned(Box<Planned>),
    Build(Box<ShieldedCall>),
}

pub(super) fn needs_build() -> ServiceError {
    ServiceError::refused(
        "needsBuild",
        "the request holds a shielded step, which the spender's wallet builds. Run it with POST /v1/intents.",
    )
}

/// Checks the request itself: its inputs compile, and each implementation's `applies` checks that
/// need no account hold.
pub async fn check_request(service: &Service, request: &ApiPlanRequest) -> Result<(), ServiceError> {
    let request = request.value()?;
    let references = references(&request)?;
    let documents = Registry { chain: &service.chain }.intent_documents(&references).await?;
    let catalog = catalog(documents.iter().flat_map(|intent| [&intent.interface, &intent.implementation]))?;
    let mut request = request.clone();
    take_stored_executes(&mut request)?;
    let mut request = crate::amounts::in_base_units(&service.chain, &catalog, &request, None).await?;
    set_stated_signers(&catalog, &mut request)?;
    let text = request.to_string();
    let compiled = catalog.compile_plan(&text).map_err(|report| ServiceError::compile(&report, &text))?;
    let payers = Payers { fee: &compiled.payers.fee, rent: &compiled.payers.rent };

    for intent in &compiled.intents {
        let recipe =
            intents_engine::Recipe::parse(&intent.interface.bytes, &intent.implementation.bytes, &intent.bytes, payers)
                .map_err(|error| {
                    ServiceError::refused("doesNotApply", format!("the implementation refuses the intent: {error}"))
                })?;

        if let Some(refusal) = crate::destinations::refusal(&service.chain, &recipe).await? {
            return Err(ServiceError::refused("destinationCannotSpend", refusal.message));
        }
    }

    Ok(())
}

/// Plans `text` with the registry's documents. A remote call or a shielded spend takes `answer`
/// when it is set.
pub(super) async fn planned(
    service: &Service,
    request: &ApiPlanRequest,
    answer: Option<RemoteAnswer>,
) -> Result<Planning, ServiceError> {
    planned_until(service, request, answer, PlanTerms::default()).await
}

/// As [`planned`], with the terms that a signed text states beside its intents.
pub(crate) async fn planned_until(
    service: &Service,
    request: &ApiPlanRequest,
    answer: Option<RemoteAnswer>,
    terms: PlanTerms,
) -> Result<Planning, ServiceError> {
    let display_lists = request.display_lists.clone();
    let mut request = request.value()?;
    let found_executes = add_stored_executes(service, &mut request).await?;
    let registry = Registry { chain: &service.chain };
    let documents = registry.intent_documents(&references(&request)?).await?;
    let stored = take_stored_executes(&mut request)?;
    let catalog = catalog(documents.iter().flat_map(|intent| [&intent.interface, &intent.implementation]))?;
    let mut request = crate::amounts::in_base_units(&service.chain, &catalog, &request, None).await?;
    set_stated_signers(&catalog, &mut request)?;
    let text = request.to_string();
    let compiled = catalog.compile_plan(&text).map_err(|report| ServiceError::compile(&report, &text))?;
    let display_names = crate::labels::display_names(service, &display_lists).await?;
    let inputs = PlannerInputs {
        compiled: &compiled,
        stored: &stored,
        display_names: &display_names,
        terms,
        estimates: Estimates::default(),
    };
    let plan_request = inputs.request();

    Ok(match plan(service, &plan_request, answer).await? {
        Answered::Plan(plan) => {
            Planning::Planned(Box::new(Planned { plan: *plan, output: compiled.output, found_executes }))
        }
        Answered::Build(call) => Planning::Build(call),
    })
}

/// Sets each stated signer that the request leaves out to the address that the implementation
/// declares, so the person never names one (`intents_client::set_stated_signers`).
fn set_stated_signers(catalog: &intents_compiler::Catalog, request: &mut Value) -> Result<(), ServiceError> {
    intents_client::set_stated_signers(catalog, request).map_err(|reason| ServiceError::refused("newAccount", reason))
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
