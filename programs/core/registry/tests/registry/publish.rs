//! The compute of `publish`, which runs `parse_without_hints` on the document, and its checks of the
//! measurements.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use intents_program_testing::definitions;
use intents_spec::wire::DocumentKind;
use intents_spec::Implementation;
use registry::RegistryError;

use crate::chained::{EARN, EARN_REMOTELY};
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

/// A source that this registry does not know must not publish, because a later registry can give its
/// tag a meaning. A measurement also names only values that the interface has.
#[test]
fn publish_refuses_a_measurement_that_execute_cannot_read() {
    const OUTPUT: usize = 0;
    const SOURCE_TAG: usize = 1;
    const OWNER_INDEX: usize = 3;
    const SECOND_OUTPUT: usize = 7;

    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "chewing.glass").unwrap();
    let mut catalog = catalog(&organization);
    let earn = catalog.compile_interface(EARN).map_err(report).unwrap().clone();
    let remote = catalog.compile_implementation(EARN_REMOTELY).map_err(report).unwrap().clone();
    organization.publish(&mut svm, &earn.id.name, &earn.bytes, None).unwrap();
    let earn_index = organization.index(DocumentKind::Interface, &earn.id.name);

    let measurements = bytemuck::cast_slice::<_, u8>(
        Implementation::parse(&remote.bytes).unwrap().implementation_measured_outputs().unwrap(),
    );
    let measurements_at = remote.bytes.windows(measurements.len()).position(|window| window == measurements).unwrap();
    let mut publish = |document: &[u8]| organization.publish(&mut svm, &remote.id.name, document, Some(earn_index));

    for (at, value) in [(SOURCE_TAG, 3), (OUTPUT, 5), (OWNER_INDEX, 6), (SECOND_OUTPUT, 0)] {
        let mut changed = remote.bytes.clone();
        changed[measurements_at + at] = value;

        let refused = publish(&changed).unwrap_err();
        assert!(refused.is(RegistryError::BadDocument), "byte {at}: {refused}");
    }

    publish(&remote.bytes).unwrap();
}
