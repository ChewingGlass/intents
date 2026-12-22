//! The registry program in LiteSVM: its instructions, then `begin_intent` for static and program
//! recipes against plans from the real planner.

mod administration;
mod check_direct;
mod check_render;
mod client;
mod closing;
mod configuration;
mod execute;
mod fixture;
mod flows;
mod follows;
mod guard_hooks;
mod guarded;
mod intents;
mod labels;
mod mutable_accounts;
mod orca;
mod payment;
mod plans;
mod publish;
mod registry_client;
mod relay_fee;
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
mod wrong_accounts;
