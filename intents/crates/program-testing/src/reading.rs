use litesvm::LiteSVM;
use sdp_intents_planner::{
    AccountMap, CheckStep, Funder, ReadRequest, ReadResult, ReadStep, Reader, StatedCheck, Witness,
};
use sdp_intents_spec::Address;

use crate::{fetch, simulate, Documents, SCRATCH};

/// A read's result, and the builder simulations that it took.
pub struct ReadRun {
    pub simulations: usize,
    pub result: ReadResult,
}

/// Runs the read of `documents` over LiteSVM, as the service's `POST /v1/read` runs it over the
/// cache. The fee payer funds a builder's simulation.
pub fn read(svm: &LiteSVM, documents: &Documents) -> Result<ReadRun, String> {
    let request = ReadRequest {
        interface: &documents.interface,
        implementation: &documents.implementation,
        intent: &documents.intent,
        funder: Some(Funder::Account(documents.fee_payer)),
    };
    let mut reader = Reader::new(request, SCRATCH).map_err(|error| error.to_string())?;
    let mut accounts = AccountMap::default();
    let mut simulations: usize = 0;

    loop {
        match reader.next(&accounts).map_err(|error| error.to_string())? {
            ReadStep::Fetch(addresses) => {
                let fetched = addresses.iter().map(|address| fetch(svm, address)).collect();
                accounts.insert_fetched(&addresses, fetched);
            }
            ReadStep::Simulate(simulation) => {
                simulations = simulations.saturating_add(1);
                reader.simulated(simulate(svm, &simulation)).map_err(|error| error.to_string())?;
            }
            ReadStep::Call(_) => return Err("a program read calls no endpoint".into()),
            ReadStep::Done(result) => return Ok(ReadRun { simulations, result: *result }),
        }
    }
}

/// Whether `stated` builds instructions that hash to `instructions_hash`, as the service checks a
/// read's `intent` output (spec 1.11). `funder` pays a builder's simulation.
pub fn check_stated(
    svm: &LiteSVM,
    stated: &Witness<'_>,
    instructions_hash: [u8; 32],
    funder: Address,
) -> Result<bool, String> {
    let mut check = StatedCheck::new(stated, instructions_hash, Funder::Account(funder), SCRATCH)
        .map_err(|error| error.to_string())?;
    let mut accounts = AccountMap::default();

    loop {
        match check.next(&accounts).map_err(|error| error.to_string())? {
            CheckStep::Fetch(addresses) => {
                let fetched = addresses.iter().map(|address| fetch(svm, address)).collect();
                accounts.insert_fetched(&addresses, fetched);
            }
            CheckStep::Simulate(simulation) => {
                check.simulated(simulate(svm, &simulation)).map_err(|error| error.to_string())?;
            }
            CheckStep::Done(matches) => return Ok(matches),
        }
    }
}
