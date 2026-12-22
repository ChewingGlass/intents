//! A removed interface version has no document to compare a new version with, so its major takes no
//! version beside it. A removal stops no implementation.

use anchor_v2_testing::litesvm::LiteSVM;
use intents_program_testing::definitions;
use intents_spec::wire::SemverV1;
use registry::RegistryError;

use crate::client::{system_program, version};
use crate::execute::Transfer;
use crate::fixture::Organization;
use crate::flows::{interface_document, INTERFACE};
use crate::intents::{catalog, report, Published};
use crate::svm::{svm, Failure, SOL};

const MEMO: &str = r#",
    { "name": "memo", "type": "string", "optional": true }"#;
const NOTE: &str = r#",
    { "name": "note", "type": "string", "optional": true }"#;

/// `token.transfer` at `version`, with `last_input` in place of the memo.
fn ending_with(organization: &Organization, last_input: &str, version: &SemverV1) -> Result<Vec<u8>, Failure> {
    let text = definitions::TOKEN_TRANSFER
        .replace(r#""version": "1.1.0""#, &format!(r#""version": "{version}""#))
        .replace(MEMO, last_input);

    Ok(catalog(organization).compile_interface(&text).map_err(report)?.bytes.clone())
}

/// An index that lists `live`, without a memo, and `removed`, which had a memo. The head is 2.0.0.
fn index_with_removed(live: Option<SemverV1>, removed: &SemverV1) -> Result<(LiteSVM, Organization), Failure> {
    let mut svm = svm()?;
    let organization = Organization::create(&mut svm, "chewing.glass")?;

    if let Some(live) = live {
        organization.publish(&mut svm, INTERFACE, &ending_with(&organization, "", &live)?, None)?;
    }

    organization.publish(&mut svm, INTERFACE, &ending_with(&organization, MEMO, removed)?, None)?;
    organization.publish_head(&mut svm, INTERFACE, &interface_document(&organization, "2.0.0")?)?;
    organization.remove_interface(&mut svm, INTERFACE, removed)?;

    Ok((svm, organization))
}

/// Each new version has a note where the removed version had its memo. An implementation of the
/// removed version would read the note as the memo.
#[test]
fn publish_refuses_an_interface_version_beside_a_removed_one() {
    for (live, removed, new) in [
        (None, version(1, 0, 0), version(1, 0, 1)),
        (Some(version(1, 0, 0)), version(1, 1, 0), version(1, 1, 1)),
        (None, version(1, 1, 0), version(1, 0, 0)),
        (Some(version(1, 0, 0)), version(1, 1, 0), version(1, 0, 1)),
    ] {
        let (mut svm, organization) = index_with_removed(live, &removed).unwrap();
        let document = ending_with(&organization, NOTE, &new).unwrap();

        let published = organization.publish(&mut svm, INTERFACE, &document, None);

        let failed = published.err().unwrap_or_else(|| panic!("{new} is published beside the removed {removed}"));
        assert!(failed.is(RegistryError::VersionRemoved), "{new}: {failed}");
    }
}

/// The publisher replaces a version with a later one before it removes the version. The
/// implementation still names the removed version as the lowest of its range.
#[test]
fn an_implementation_runs_after_its_interface_version_is_replaced_and_removed() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let Transfer { svm, published: Published { organization, accounts, interface, .. }, .. } = &mut setup;
    organization.publish_head(svm, INTERFACE, &interface_document(organization, "1.1.1").unwrap()).unwrap();
    organization.remove_interface(svm, INTERFACE, &version(1, 1, 0)).unwrap();

    let latest = interface_document(organization, "1.1.2").unwrap();
    accounts.interface_version = organization.publish_head(svm, INTERFACE, &latest).unwrap();
    let text = interface.replace(r#""version": "1.1.0""#, r#""version": "1.1.2""#);
    *interface = Box::leak(text.into_boxed_str());

    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();
    setup.send(&bundle).unwrap();
}
