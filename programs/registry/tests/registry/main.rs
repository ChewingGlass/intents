//! The registry program in LiteSVM: its instructions, then `begin_intent` for static and program
//! recipes against plans from the real planner.

mod administration;
mod client;
mod closing;
mod config_migration;
mod configuration;
mod document_wipe;
mod fixture;
mod flows;
mod guarded;
mod intents;
mod labels;
mod orca;
mod payment;
mod plans;
mod registry_client;
mod remote_authority;
mod scratch;
mod squads;
mod svm;
mod token;
mod upgrade;
mod verifier;
mod verify_program;
mod verify_remote;
mod verify_static;
