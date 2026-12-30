//! Prepares intents against LiteSVM with the planner, as `intents-client` does against RPC, so a
//! program's tests run the same `prepare` that the service runs.
//!
//! ```no_run
//! use intents_program_testing::{definitions, prepare, send, svm, Documents};
//!
//! # fn run(intent: &str, fee_payer: &solana_address::Address, signers: &[&anchor_v2_testing::Keypair]) -> Result<(), Box<dyn std::error::Error>> {
//! let mut svm = svm()?;
//! let documents =
//!     Documents::compile(&[definitions::TOKEN_TRANSFER], &[definitions::SYSTEM_TRANSFER], intent, fee_payer)?;
//! let plan = prepare(&svm, &documents)?;
//! send(&mut svm, &plan, signers).map_err(|error| format!("{error:?}"))?;
//! # Ok(())
//! # }
//! ```
//!
//! A simulation runs as a legacy transaction with the ComputeBudget instructions of its budget
//! first, although LiteSVM 0.18 also runs v1 transactions. The planner checks only the plan's instructions,
//! so those instructions do not change a check.

mod convert;
pub mod definitions;
mod documents;
mod fixtures;
mod landed;
mod outflow;
mod preparation;
mod reading;
mod sending;
mod simulation;
mod verification;

use intents_spec::Address;
const SCRATCH: Address = Address([0x5c; 32]);
const TOKEN_ACCOUNT_RENT: u64 = 2_039_280;
/// The organization folders of `definitions`. A test pins the list to the folders.
const ORGANIZATIONS: [&str; 3] = ["chewing.glass", "ore.com", "solana.org"];
const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions");
pub use convert::budget_instructions;
pub use documents::Documents;
pub use fixtures::{
    fetch, fixture_program, load_fixture_accounts, spl_token_account, svm, wrapped_sol_account, WRAPPED_SOL,
};
pub use landed::send_landed;
pub use preparation::{
    built, prepare, prepare_answering, prepare_intents, prepare_recorded, prepare_request, prepare_with_stored,
    Prepared, PreparedSimulation,
};
pub use reading::{read, ReadRun};

pub use outflow::system_outflow;
pub use sending::{send, send_instructions, send_transaction, send_v1_transaction, v1_size, SendError};
pub use simulation::simulate;
pub use verification::{verify, verify_known, verify_reviewed};

#[cfg(test)]
mod tests {
    use super::{DEFINITIONS, ORGANIZATIONS};

    #[test]
    fn the_organizations_are_the_folders_of_the_definitions() {
        let folders = intents_compiler::organization_folders(std::path::Path::new(DEFINITIONS));
        let names: Vec<&str> = folders.iter().filter_map(|folder| folder.file_name()?.to_str()).collect();

        assert_eq!(names, ORGANIZATIONS);
    }
}
