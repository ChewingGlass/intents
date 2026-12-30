use super::verification::lookup_tables;
use crate::{Service, ServiceError};
use intents_chain::Freshness;
use intents_client::{fresh_address, remote};
use intents_planner::{Account, AccountMap, Plan, PlanRequest, Planner, RemoteAnswer, RemoteCall, ShieldedCall, Step};
use intents_spec::Address;

/// A plan, or the shielded spend that the planner waits for.
pub(super) enum Answered {
    Plan(Box<Plan>),
    Build(Box<ShieldedCall>),
}

/// Plans over the live chain, where each account of `projected` holds its state there instead. A
/// fetch never replaces a projected account.
pub(super) async fn plan(
    service: &Service,
    request: &PlanRequest<'_>,
    answer: Option<RemoteAnswer>,
    projected: &[(Address, Account)],
) -> Result<Answered, ServiceError> {
    let chain = &service.chain;
    let mut planner = Planner::new(request, fresh_address())?;
    let (projected, states): (Vec<Address>, Vec<Option<Account>>) =
        projected.iter().map(|(address, account)| (*address, Some(account.clone()))).unzip();
    let mut accounts = AccountMap::default();
    accounts.insert_fetched(&projected, states.clone());

    loop {
        match planner.next(&accounts)? {
            Step::Fetch(addresses) => {
                let fetched = chain.accounts(&addresses, Freshness::Live).await?;
                accounts.insert_fetched(&addresses, fetched);
                accounts.insert_fetched(&projected, states.clone());
            }
            Step::Simulate(simulation) => {
                let result = chain.simulate(&simulation, &accounts).await?;
                planner.simulated(result).map_err(|error| ServiceError::simulated(error, &simulation))?
            }
            Step::Call(call) => match &answer {
                Some(answer) => planner.called(answer.clone())?,
                None => planner.called(call_remote(service, &call).await?)?,
            },
            Step::Shield(call) => match &answer {
                Some(answer) => planner.called(answer.clone())?,
                None => return Ok(Answered::Build(Box::new(call))),
            },
            Step::Done(plan) => return Ok(Answered::Plan(plan)),
        }
    }
}

/// Calls a remote recipe's endpoint through the service's one transport. The planner checks the
/// answer as it checks any recipe.
async fn call_remote(service: &Service, call: &RemoteCall) -> Result<RemoteAnswer, ServiceError> {
    let reply = service.remote.post_json(&call.url, &remote::request_body(call)).await?;
    let answer = remote::answered(reply.status, &reply.answer)?;
    let tables = lookup_tables(&service.chain, &answer.lookup_tables()).await?;

    Ok(answer.read(&tables)?)
}
