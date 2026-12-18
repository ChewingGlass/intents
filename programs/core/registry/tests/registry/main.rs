//! The registry program in LiteSVM: its instructions, then `begin_intent` for static and program
//! recipes against plans from the real planner.

mod administration;
mod client;
mod closing;
mod configuration;
mod execute;
mod fixture;
mod flows;
mod guarded;
mod intents;
mod labels;
mod mutable_accounts;
mod orca;
mod payment;
mod plans;
mod publish;
mod registry_client;
mod remote_authority;
mod result_account;
mod scratch;
mod squads;
mod svm;
mod token;
mod upgrade;
mod vector;
mod verifier;
mod verify_program;
mod verify_remote;
mod verify_static;
