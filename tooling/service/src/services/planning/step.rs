use super::execution::{plan, Answered};
use super::inputs::{Evidence, PlannerInputs};
use super::references::references;
use crate::registry::{catalog, Registry};
use crate::requests::plan::PlanRequest as ApiPlanRequest;
use crate::{Service, ServiceError};
use intents_client::{instructions_only, json as plan_json, prepared};
use intents_compiler::PlanOutput;
use intents_planner::{Payers, Plan, RemoteAnswer, ShieldedCall};
use serde_json::Value;

/// A plan request as `DESIGN.md`, section 4.1, writes it. The documents come from the registry.
/// With `tamper`, the transaction differs from the plan, as `tamper` says. A request for the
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
        let Planned { mut plan, output, found_output_intents } = match planned(service, request, built).await? {
            Planning::Planned(planned) => *planned,
            Planning::Build(call) => return Ok(Prepared::Build(call)),
        };

        if self.tamper {
            tamper_with(&mut plan);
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
        with_found_output_intents(&mut json, found_output_intents);

        Ok(Prepared::Step(PreparedStep { json, facts }))
    }
}

/// Shows the output intents that the service found as `foundOutputIntents` of their intent in the plan.
fn with_found_output_intents(plan: &mut Value, found_output_intents: Vec<Option<Value>>) {
    let intents = plan.get_mut("intents").and_then(Value::as_array_mut).into_iter().flatten();

    intents.zip(found_output_intents).for_each(|(intent, found)| {
        if let (Some(intent), Some(found)) = (intent.as_object_mut(), found) {
            intent.insert("foundOutputIntents".to_owned(), found);
        }
    });
}

pub(crate) struct Planned {
    pub plan: Plan,
    pub output: PlanOutput,
    /// The output intents that the service found for each intent, which the request did not hold.
    found_output_intents: Vec<Option<Value>>,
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
    let output_intents = crate::nested::take_output_intents(&mut request);
    output_intents
        .iter()
        .try_for_each(|output_intents| crate::nested::compile_output_intents(&catalog, output_intents).map(drop))?;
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
    planned_until(service, request, answer, None).await
}

/// As [`planned`]. A set `expires_at` is the Clock time after which the plan cannot land, so that
/// the steps of one signed text expire together.
pub(crate) async fn planned_until(
    service: &Service,
    request: &ApiPlanRequest,
    answer: Option<RemoteAnswer>,
    expires_at: Option<u64>,
) -> Result<Planning, ServiceError> {
    let display_lists = request.display_lists.clone();
    let mut request = request.value()?;
    let found_output_intents = crate::output_intents::add_output_intents(service, &mut request).await?;
    let registry = Registry { chain: &service.chain };
    let documents = registry.intent_documents(&references(&request)?).await?;
    let output_intents = crate::nested::take_output_intents(&mut request);
    let catalog = catalog(documents.iter().flat_map(|intent| [&intent.interface, &intent.implementation]))?;
    let mut request = crate::amounts::in_base_units(&service.chain, &catalog, &request, None).await?;
    set_stated_signers(&catalog, &mut request)?;
    let text = request.to_string();
    let compiled = catalog.compile_plan(&text).map_err(|report| ServiceError::compile(&report, &text))?;
    let evidence = Evidence::compile(&catalog, &output_intents)?;
    let output_intents = evidence.output_intents();
    let display_names = crate::labels::display_names(service, &display_lists).await?;
    let inputs = PlannerInputs {
        compiled: &compiled,
        output_intents: &output_intents,
        display_names: &display_names,
        expires_at,
    };
    let plan_request = inputs.request();

    Ok(match plan(service, &plan_request, answer).await? {
        Answered::Plan(plan) => {
            Planning::Planned(Box::new(Planned { plan: *plan, output: compiled.output, found_output_intents }))
        }
        Answered::Build(call) => Planning::Build(call),
    })
}

/// Sets each stated signer that the request leaves out to the address that the implementation
/// declares, so the person never names one (`intents_client::set_stated_signers`).
fn set_stated_signers(catalog: &intents_compiler::Catalog, request: &mut Value) -> Result<(), ServiceError> {
    intents_client::set_stated_signers(catalog, request).map_err(|reason| ServiceError::refused("newAccount", reason))
}

fn tamper_with(plan: &mut Plan) {
    let first_built = plan.intents.first().map(|intent| intent.span.start);
    let byte = first_built
        .and_then(|position| plan.transaction.instructions.get_mut(position))
        .and_then(|instruction| instruction.data.last_mut());

    if let Some(byte) = byte {
        *byte = byte.wrapping_add(1);
    }
}
