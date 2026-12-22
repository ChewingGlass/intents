//! The registry program in LiteSVM: its instructions, then `execute` for static and program
//! recipes against plans from the real planner.

mod administration;
mod chained;
mod chained_flows;
mod chained_policy;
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
mod orca;
mod payment;
mod plans;
mod publish;
mod registry_client;
mod relay_fee;
mod remote_authority;
mod result_account;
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
