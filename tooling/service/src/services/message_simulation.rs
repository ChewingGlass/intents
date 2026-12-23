//! The simulation of a compiled message, for the reason of a failure that its sender states without
//! logs.

use intents_client::message::{LookupTable, WireMessage};
use intents_planner::{AccountMap, FixedMessage, PlanError, Simulation, SimulationResult};

use crate::{Service, ServiceError};

pub(crate) struct FailedRun {
    pub error: String,
    pub logs: Vec<String>,
}

impl From<FailedRun> for ServiceError {
    fn from(FailedRun { error, logs }: FailedRun) -> Self {
        PlanError::Simulation { error, logs }.into()
    }
}

/// `None` when `message` runs, and when the simulation gives no answer.
pub(crate) async fn failed_run(service: &Service, message: &WireMessage, tables: &[LookupTable]) -> Option<FailedRun> {
    let transaction = message.decode(tables).ok()?;
    let lookup_tables = tables.iter().map(|table| table.address).collect();
    let fixed = FixedMessage { bytes: message.bytes().to_vec(), lookup_tables };
    let simulation = Simulation { transaction, observe: Vec::new(), fixed: Some(fixed), state: Vec::new() };
    let SimulationResult { error, logs, .. } =
        service.chain.simulate(&simulation, &AccountMap::default()).await.ok()?;

    error.map(|error| FailedRun { error, logs })
}
