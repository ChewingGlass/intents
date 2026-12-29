//! The TypeScript types of the service's answers, which `@intents/client` imports from
//! `service-types.ts`. This test fails when the committed file differs from the Rust types. Run
//! `INTENTS_WRITE_TYPES=1 cargo test -p intents-service typescript` to write it again.

use ts_rs::{Config, TS};

use crate::error::{ErrorCode, Refusal, RefusalBody};
use crate::labels::{LabelEntry, LabelList};
use crate::planning::RentCap;
use crate::vectors;

const TYPES_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packages/intents-client/src/service-types.ts");

const HEADER: &str =
    "// Generated from the service's Rust types by `INTENTS_WRITE_TYPES=1 cargo test -p intents-service typescript`.
// Do not edit.
";

fn declarations() -> String {
    let config = Config::new().with_large_int("number");
    let declarations = [
        ErrorCode::decl(&config),
        Refusal::decl(&config),
        RefusalBody::decl(&config),
        vectors::Scheme::decl(&config),
        vectors::Created::decl(&config),
        vectors::WalletCard::decl(&config),
        vectors::Discovered::decl(&config),
        vectors::Prepared::decl(&config),
        crate::registry::HeldBackVersion::decl(&config),
        vectors::StepBuilder::decl(&config),
        crate::builder_program::BuilderProgram::decl(&config),
        crate::builder_program::Deployment::decl(&config),
        crate::builder_program::Upgrade::decl(&config),
        crate::verified_builds::VerifiedBuild::decl(&config),
        vectors::SubmittedMessageBytes::decl(&config),
        vectors::Submitted::decl(&config),
        vectors::ScopeSetupMessages::decl(&config),
        vectors::PreparedCancel::decl(&config),
        vectors::Relayed::decl(&config),
        LabelList::decl(&config),
        LabelEntry::decl(&config),
        RentCap::decl(&config),
        crate::organizations::OrganizationSummary::decl(&config),
        crate::organizations::DocumentCounts::decl(&config),
        crate::organizations::ProgramSummary::decl(&config),
        crate::organizations::RestrictionTallies::decl(&config),
        crate::profiles::Profile::decl(&config),
        crate::profiles::ProfileSource::decl(&config),
    ];

    declarations
        .iter()
        .map(|declaration| format!("\nexport {declaration}\n"))
        .fold(HEADER.to_owned(), |file, next| file + &next)
}

#[test]
fn the_typescript_types_match_the_rust_types() {
    let generated = declarations();
    if std::env::var_os("INTENTS_WRITE_TYPES").is_some() {
        std::fs::write(TYPES_PATH, &generated).unwrap();
    }

    assert_eq!(
        std::fs::read_to_string(TYPES_PATH).unwrap_or_default(),
        generated,
        "run INTENTS_WRITE_TYPES=1 cargo test -p intents-service typescript"
    );
}
