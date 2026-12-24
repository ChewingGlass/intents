//! `POST /v1/reads`: many reads in one request (`DESIGN.md`, 4.20). The batch loads every document
//! in three calls: the indexes that the reads name, the approved implementation indexes of the reads
//! that name no implementation, then the versions and their organizations. The reads then run in
//! rounds over one account map. Each round fetches the accounts that every read and every builder
//! simulation needs in one `getMultipleAccounts` for each 100 addresses, so no account is fetched
//! twice. A read without an implementation takes the one approved implementation whose `applies`
//! checks hold, which the same rounds decide.

mod documents;

use crate::ErrorCode;
use futures_util::future;
use serde_json::{json, Value};

use intents_chain::{simulation_accounts, ChainError, Freshness};
use intents_client::fresh_address;
use intents_engine::{EngineError, Payers, Recipe, Resolution};
use intents_planner::{
    AccountMap, Funder, PlanError, ReadRequest, ReadResult, ReadStep, Reader, RemoteCall, Simulation,
};
use intents_spec::Address;

use crate::error::ServiceError;
use crate::read::{answer, call_endpoint, funder, read_failure};
use crate::registry::Document;
use crate::requests::planning::ReadsRequest;
use crate::Service;
use documents::{compile, load, Implementing, Loaded};

const MAX_BATCH_READS: usize = 100;

/// The `read` address levels of an `applies` check, then the rounds of one read (`read.rs`).
const MAX_BATCH_ROUNDS: usize = 16;

/// A read has no payer, as in the reader.
static NOBODY: Address = Address([0; 32]);

/// Where one read is in the rounds.
enum Task<'a> {
    Selecting { fits: Vec<Fit<'a>>, start: ReadStart<'a> },
    Reading { loaded: &'a Loaded, chosen: usize, reader: Box<Reader<'a>> },
    Finished(Result<Finished, ServiceError>),
}

/// What a read needs to start its reader once it knows its implementation.
#[derive(Clone, Copy)]
struct ReadStart<'a> {
    loaded: &'a Loaded,
    compiled: &'a [Result<Vec<u8>, ServiceError>],
    scratch: Address,
    funder: Option<Funder>,
}

/// Whether one implementation's `applies` checks hold for the read's inputs.
enum Fit<'a> {
    Pending(Box<Recipe<'a>>),
    Applies,
    DoesNotApply(String),
}

struct Finished {
    chosen: usize,
    result: ReadResult,
}

/// What a task needs before its next step.
enum Need {
    Fetch(Vec<Address>),
    Simulate(Box<Simulation>),
    Call(RemoteCall),
}

pub async fn reads(service: &Service, body: &ReadsRequest) -> Result<Value, ServiceError> {
    if body.reads.len() > MAX_BATCH_READS {
        return Err(ServiceError::invalid_request(format!("a batch holds at most {MAX_BATCH_READS} reads")));
    }

    let funder = funder(&service.chain, body.funder.as_deref())?;
    let loaded = load(service, &body.reads).await?;
    let compiled =
        future::join_all(body.reads.iter().zip(&loaded).map(|(read, loaded)| compile(service, read, loaded))).await;

    let scratches: Vec<Address> = body.reads.iter().map(|_| fresh_address()).collect();
    // A fresh address holds no account, so the rounds never fetch a scratch account or the funder.
    let mut accounts = AccountMap::default();
    let simulated_funder = match funder {
        Some(Funder::Simulated(address)) => Some(address),
        Some(Funder::Account(_)) | None => None,
    };
    let fresh: Vec<Address> = scratches.iter().copied().chain(simulated_funder).collect();
    accounts.insert_fetched(&fresh, vec![None; fresh.len()]);

    let mut tasks: Vec<Task<'_>> = loaded
        .iter()
        .zip(&compiled)
        .zip(&scratches)
        .map(|((loaded, compiled), scratch)| Task::new(loaded, compiled, *scratch, funder))
        .collect();
    run(service, &mut tasks, &mut accounts).await?;

    let answers = tasks.into_iter().zip(&loaded).map(|(task, loaded)| async move {
        let finished = match task {
            Task::Finished(finished) => finished?,
            Task::Selecting { .. } | Task::Reading { .. } => {
                return Err(ServiceError::refused(
                    ErrorCode::Read,
                    format!("the read needs more than {MAX_BATCH_ROUNDS} rounds"),
                ))
            }
        };
        let loaded = loaded.as_ref().map_err(clone_error)?;
        let implementation = loaded.implementations.get(finished.chosen).ok_or(PlanError::OutOfOrder)?;

        answer(service, &loaded.interface, &implementation.document, &finished.result).await
    });
    let reads: Vec<Value> = future::join_all(answers)
        .await
        .into_iter()
        .map(|answer| answer.unwrap_or_else(|error| error_json(&error)))
        .collect();

    Ok(json!({ "reads": reads }))
}

/// Runs every task to its end, a round at a time.
async fn run(service: &Service, tasks: &mut [Task<'_>], accounts: &mut AccountMap) -> Result<(), ServiceError> {
    for _ in 0..MAX_BATCH_ROUNDS {
        let needs: Vec<(usize, Need)> =
            tasks.iter_mut().enumerate().filter_map(|(at, task)| Some((at, task.advance(accounts)?))).collect();

        if needs.is_empty() {
            return Ok(());
        }

        let wanted = needs.iter().flat_map(|(_, need)| match need {
            Need::Fetch(addresses) => addresses.clone(),
            Need::Simulate(simulation) => simulation_accounts(simulation),
            Need::Call(_) => Vec::new(),
        });
        let missing = wanted.fold(Vec::new(), |mut missing: Vec<Address>, address| {
            if accounts.get(&address).is_none() && !missing.contains(&address) {
                missing.push(address);
            }

            missing
        });

        if !missing.is_empty() {
            let fetched = service.chain.accounts(&missing, Freshness::Live).await?;
            accounts.insert_fetched(&missing, fetched);
        }

        let known = &*accounts;
        let outcomes = future::join_all(needs.into_iter().map(|(at, need)| async move {
            let outcome = match need {
                Need::Fetch(_) => Outcome::Fetched,
                Need::Simulate(simulation) => Outcome::Simulated(service.chain.simulate(&simulation, known).await),
                Need::Call(call) => Outcome::Called(call_endpoint(&service.remote, &call).await),
            };

            (at, outcome)
        }))
        .await;

        for (at, outcome) in outcomes {
            if let Some(task) = tasks.get_mut(at) {
                task.take(outcome);
            }
        }
    }

    Ok(())
}

enum Outcome {
    Fetched,
    Simulated(Result<intents_planner::SimulationResult, ChainError>),
    Called(Result<serde_json::Map<String, Value>, ServiceError>),
}

impl<'a> Task<'a> {
    /// A read that names its implementation reads it at once, and its reader checks the `applies`
    /// checks. Any other read first finds the one implementation that applies.
    fn new(
        loaded: &'a Result<Loaded, ServiceError>,
        compiled: &'a [Result<Vec<u8>, ServiceError>],
        scratch: Address,
        funder: Option<Funder>,
    ) -> Self {
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(error) => return Self::Finished(Err(clone_error(error))),
        };
        let start = ReadStart { loaded, compiled, scratch, funder };

        if loaded.implementation_named {
            return start.read(0);
        }

        let fits = loaded
            .implementations
            .iter()
            .zip(compiled)
            .map(|(implementation, intent)| Fit::of(&loaded.interface, implementation, intent))
            .collect();

        Self::Selecting { fits, start }
    }

    /// What the task needs next. It steps on until it needs the chain, a simulation, or an
    /// endpoint, or until it ends.
    fn advance(&mut self, accounts: &AccountMap) -> Option<Need> {
        loop {
            match self {
                Self::Finished(_) => return None,
                Self::Selecting { fits, start } => {
                    let missing: Vec<Address> = fits.iter_mut().flat_map(|fit| fit.resolve(accounts)).collect();

                    if !missing.is_empty() {
                        return Some(Need::Fetch(missing));
                    }

                    *self = match selected(start.loaded, fits) {
                        Ok(chosen) => start.read(chosen),
                        Err(error) => Self::Finished(Err(error)),
                    };
                }
                Self::Reading { loaded, chosen, reader } => {
                    return match reader.next(accounts) {
                        Ok(ReadStep::Fetch(addresses)) => Some(Need::Fetch(addresses)),
                        Ok(ReadStep::Simulate(simulation)) => Some(Need::Simulate(Box::new(simulation))),
                        Ok(ReadStep::Call(call)) => Some(Need::Call(call)),
                        Ok(ReadStep::Done(result)) => {
                            *self = Self::Finished(Ok(Finished { chosen: *chosen, result: *result }));
                            None
                        }
                        Err(error) => {
                            *self = Self::Finished(Err(chosen_read_failure(error, loaded, *chosen)));
                            None
                        }
                    };
                }
            }
        }
    }

    fn take(&mut self, outcome: Outcome) {
        let Self::Reading { reader, .. } = self else {
            return;
        };

        let taken = match outcome {
            Outcome::Fetched => return,
            Outcome::Simulated(result) => {
                result.map_err(ServiceError::from).and_then(|result| reader.simulated(result).map_err(Into::into))
            }
            Outcome::Called(outputs) => outputs.and_then(|outputs| reader.called(&outputs).map_err(Into::into)),
        };

        if let Err(error) = taken {
            *self = Self::Finished(Err(error));
        }
    }
}

impl<'a> ReadStart<'a> {
    fn read(self, chosen: usize) -> Task<'a> {
        let (Some(implementation), Some(intent)) = (self.loaded.implementations.get(chosen), self.compiled.get(chosen))
        else {
            return Task::Finished(Err(PlanError::OutOfOrder.into()));
        };
        let intent = match intent {
            Ok(intent) => intent,
            Err(error) => return Task::Finished(Err(clone_error(error))),
        };
        let request = ReadRequest {
            interface: &self.loaded.interface.bytes,
            implementation: &implementation.document.bytes,
            intent,
            funder: self.funder,
        };

        match Reader::new(request, self.scratch) {
            Ok(reader) => Task::Reading { loaded: self.loaded, chosen, reader: Box::new(reader) },
            Err(error) => Task::Finished(Err(error.into())),
        }
    }
}

impl<'a> Fit<'a> {
    fn of(
        interface: &'a Document,
        implementation: &'a Implementing,
        intent: &'a Result<Vec<u8>, ServiceError>,
    ) -> Self {
        let intent = match intent {
            Ok(intent) => intent,
            Err(error) => return Self::DoesNotApply(error.message.clone()),
        };
        let payers = Payers { fee: &NOBODY, rent: &NOBODY };

        match Recipe::parse(&interface.bytes, &implementation.document.bytes, intent, payers) {
            Ok(recipe) => Self::Pending(Box::new(recipe)),
            Err(error) => Self::DoesNotApply(error.to_string()),
        }
    }

    /// The accounts that the recipe needs before it decides its `applies` checks.
    fn resolve(&mut self, accounts: &AccountMap) -> Vec<Address> {
        let Self::Pending(recipe) = self else {
            return Vec::new();
        };

        match recipe.resolve(accounts) {
            Ok(Resolution::Complete) => *self = Self::Applies,
            Ok(Resolution::Missing(missing)) => return missing.addresses().copied().collect(),
            Err(EngineError::AppliesFailed { .. }) => {
                *self = Self::DoesNotApply("its `applies` checks fail".to_owned())
            }
            Err(error) => *self = Self::DoesNotApply(error.to_string()),
        }

        Vec::new()
    }
}

/// The one implementation that applies. None, or more than one, is the read's error.
fn selected(loaded: &Loaded, fits: &[Fit<'_>]) -> Result<usize, ServiceError> {
    let applying: Vec<usize> =
        (0..).zip(fits).filter(|(_, fit)| matches!(fit, Fit::Applies)).map(|(at, _)| at).collect();

    match applying.as_slice() {
        [only] => Ok(*only),
        [] => {
            let reasons: Vec<String> = loaded
                .implementations
                .iter()
                .zip(fits)
                .filter_map(|(implementation, fit)| match fit {
                    Fit::DoesNotApply(reason) => Some(format!("{}: {reason}", implementation.reference)),
                    Fit::Pending(_) | Fit::Applies => None,
                })
                .collect();

            Err(ServiceError {
                details: json!({ "implementations": reasons }),
                ..ServiceError::not_found(
                    ErrorCode::NoImplementation,
                    format!("no approved implementation of {} applies to the inputs", loaded.requested_interface),
                )
            })
        }
        _ => {
            let names: Vec<&str> = applying
                .iter()
                .filter_map(|at| loaded.implementations.get(*at))
                .map(|implementation| implementation.reference.as_str())
                .collect();

            Err(ServiceError::refused(
                ErrorCode::AmbiguousImplementation,
                format!("{} apply to the inputs", names.join(" and ")),
            ))
        }
    }
}

fn chosen_read_failure(error: PlanError, loaded: &Loaded, chosen: usize) -> ServiceError {
    match loaded.implementations.get(chosen) {
        Some(implementation) => {
            read_failure(error, &loaded.interface.bytes, &implementation.document.bytes, &implementation.reference)
        }
        None => error.into(),
    }
}

/// An error for each read that shares it, such as a document that two reads name.
pub(super) fn clone_error(error: &ServiceError) -> ServiceError {
    ServiceError {
        details: error.details.clone(),
        ..ServiceError::new(error.status, error.code, error.message.clone())
    }
}

fn error_json(error: &ServiceError) -> Value {
    json!({ "error": { "code": error.code, "message": error.message, "details": error.details } })
}
