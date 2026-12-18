//! The rent cap that a Squads proposal states (`DESIGN.md`, 4.7.1). A stored check lets the vault
//! lose no lamport beyond the stated intent's outflows unless the proposal states a rent cap, so an
//! intent that creates an account could never execute. `POST /v1/proposals/rent` answers the rent
//! that the stated intent spends when the vault runs it, as the planner measures it. The caller
//! writes it into its own request, so the text that a member signs states it.
//!
//! The vault pays the rent. A vault can hold tokens and no SOL, so the relay's fee payer pays the
//! simulation's fee when the service runs a relay.

use intents_client::json::{base58, from_base58};
use intents_planner::Transaction;
use intents_spec::invocation::execute_args::ExecuteArgsView;
use intents_spec::{EXECUTE, REGISTRY_PROGRAM};
use serde_json::{json, Map, Value};

use super::step::{planned, Planning};
use crate::requests::plan::{Payers, PlanRequest};
use crate::requests::planning::ProposalRentRequest;
use crate::{Service, ServiceError};

/// The rent cap of a proposal of `transaction` to `multisig`, as `{ "rentCap": "<lamports>" }`.
pub async fn proposal_rent(service: &Service, request: &ProposalRentRequest) -> Result<Value, ServiceError> {
    let multisig = from_base58(&request.multisig)
        .ok_or_else(|| ServiceError::invalid_request("`multisig` is not a base58 address"))?;
    let vault = intents_squads::vault_address(&multisig).map_err(refused)?;
    let stated = request.transaction.clone();

    let fee_payer = service.simulation_fee_payer().unwrap_or(vault);
    let payers = Payers { fee: Some(base58(&fee_payer)), rent: Some(base58(&vault)), extra: Map::new() };
    let request = PlanRequest { payers: Some(payers), intents: vec![stated], ..PlanRequest::default() };

    match planned(service, &request, None).await? {
        Planning::Planned(planned) => Ok(json!({ "rentCap": rent_cap(&planned.plan.transaction)?.to_string() })),
        Planning::Build(_) => Err(refused("the stated intent waits for a build, so its rent is unknown")),
    }
}

/// The largest rent cap of the steps of `execute`. Each stored check takes the proposal's one cap.
pub(crate) fn rent_cap(transaction: &Transaction) -> Result<u64, ServiceError> {
    let unparsed = |error| refused(format!("the stated intent's execute does not parse: {error:?}"));
    let executes = transaction
        .instructions
        .iter()
        .filter(|instruction| instruction.program == REGISTRY_PROGRAM)
        .filter_map(|instruction| instruction.data.strip_prefix(&EXECUTE[..]));
    let steps = executes.map(|data| ExecuteArgsView::parse(data).map_err(unparsed)).collect::<Result<Vec<_>, _>>()?;

    steps
        .iter()
        .flat_map(ExecuteArgsView::steps)
        .try_fold(0, |largest, step| step.map(|step| largest.max(step.rent_cap)))
        .map_err(unparsed)
}

fn refused(reason: impl Into<String>) -> ServiceError {
    ServiceError::refused("rentCap", reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use intents_planner::{Budget, Instruction};
    use intents_spec::invocation::execute_args::{AccountCount, ExecuteArgsWriter, StepView};
    use intents_spec::Address;

    /// An `execute` of steps with empty arguments and these rent caps.
    fn execute(rent_caps: &[u64]) -> Instruction {
        let step = |rent_cap: &u64| StepView {
            intent: &[],
            outputs: &[],
            bumps: &[],
            builder_bumps: &[],
            rent_cap: *rent_cap,
            accounts: &[],
            chain_len: AccountCount::new(0),
            supplied: &[],
            nested: &[0; 5],
        };
        let args = ExecuteArgsWriter {
            steps: rent_caps.iter().map(step).collect(),
            expires_at: 0,
            issued_at: 0,
            principal: None,
            relay_fee: None,
            guards: Vec::new(),
            labels: None,
        };

        Instruction { program: REGISTRY_PROGRAM, accounts: Vec::new(), data: args.instruction_data().unwrap() }
    }

    fn transaction(instructions: Vec<Instruction>) -> Transaction {
        Transaction {
            fee_payer: Address([1; 32]),
            instructions,
            budget: Budget { compute_unit_limit: 0, loaded_accounts_data_size_limit: 0, heap_size: 0 },
            priority_fee_lamports: 0,
        }
    }

    #[test]
    fn the_rent_cap_is_the_largest_of_the_steps() {
        let other = Instruction { program: Address([9; 32]), accounts: Vec::new(), data: vec![1, 2, 3] };

        assert_eq!(rent_cap(&transaction(vec![other, execute(&[844_600, 2_039_280])])).ok(), Some(2_039_280));
        assert_eq!(rent_cap(&transaction(Vec::new())).ok(), Some(0));
    }
}
