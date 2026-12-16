//! The compute of `publish`, which runs `parse_without_hints` on the document.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use intents_program_testing::definitions;
use intents_spec::wire::DocumentKind;

use crate::fixture::{Named, Organization};
use crate::intents::{catalog, read, report};
use crate::svm::{svm, Failure};

const COMPUTE_LIMIT: u64 = 200_000;

#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn measure(
    organization: &Organization,
    svm: &mut LiteSVM,
    document: &Named<'_>,
    interface_index: Option<Address>,
) -> Result<u64, Failure> {
    let published = organization.publish_measured(
        svm,
        &organization.authority,
        document.name,
        document.document,
        interface_index,
    )?;
    println!("publish, {}: {} CU", document.name, published.units);

    Ok(published.units)
}

#[test]
fn measures_publish_of_an_interface_and_an_implementation() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "chewing.glass").unwrap();
    let mut catalog = catalog(&organization);
    let transfer = catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report).unwrap().clone();
    let liquid = catalog.compile_interface(&read("interfaces/stake.liquid").unwrap()).map_err(report).unwrap().clone();
    let system = catalog.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(report).unwrap().clone();
    let transfer_index = organization.index(DocumentKind::Interface, &transfer.id.name);

    let units = [
        measure(&organization, &mut svm, &Named { name: &transfer.id.name, document: &transfer.bytes }, None),
        measure(&organization, &mut svm, &Named { name: &liquid.id.name, document: &liquid.bytes }, None),
        measure(
            &organization,
            &mut svm,
            &Named { name: &system.id.name, document: &system.bytes },
            Some(transfer_index),
        ),
    ]
    .map(Result::unwrap);

    assert!(units.iter().all(|units| *units < COMPUTE_LIMIT), "publish used {units:?} CU");
}
