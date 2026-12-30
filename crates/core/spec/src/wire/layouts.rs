//! The offset and size of each field of every stored struct outside a document: the registry's
//! accounts, the guard hook and builder ABIs, and the arguments of a call. A client reads and writes
//! these bytes by offset, so `layouts.txt` pins each one. `#[derive(Entry)]` lists the fields, and a
//! document kind's own snapshot pins the entries of its tables.

extern crate std;

use alloc::format;
use alloc::string::String;

use crate::builder::pin::BuilderPinV1;
use crate::builder::{
    AccountMetaV1, BuiltHeaderV1, IndexedHeaderV1, IndexedMetaV1, MoreAccountsHeaderV1, RefusedHeaderV1,
    ResultPointerV1, RunFirstHeaderV1, RunFirstInputV1,
};
use crate::invocation::execute_args::ChainedInputV1;
use crate::registry::guard::schedule::ScheduleHeadV1;
use crate::registry::guard_hook::{GuardClaimHeadV3, GuardStepV3};
use crate::registry::labels::{KindV1, LabelV1, LabelsHeaderV1};
use crate::registry::scope::{GuardTarget, ScopeDefaultsHeader, ScopeEntry, ScopeGuardsV3, ScopeHeader, ScopeLimit};
use crate::wire::{DocumentHeaderV1, DocumentIdV1, Entry, SemverV1};
use crate::{RestrictionsV1, ReviewDayV1, StatedSignersV1};

const SNAPSHOT: &str = include_str!("layouts.txt");
const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/wire/layouts.txt");

fn describe<T: Entry>(name: &str) -> String {
    let fields: String = T::FIELDS
        .iter()
        .map(|field| format!("{:>4} {:>3} {}: {}\n", field.offset, field.size, field.name, field.ty))
        .collect();

    format!("{name} ({} bytes)\n{fields}", core::mem::size_of::<T>())
}

fn layouts() -> String {
    [
        describe::<DocumentHeaderV1>("DocumentHeaderV1"),
        describe::<DocumentIdV1>("DocumentIdV1"),
        describe::<SemverV1>("SemverV1"),
        describe::<StatedSignersV1>("StatedSignersV1"),
        describe::<RestrictionsV1>("RestrictionsV1"),
        describe::<ReviewDayV1>("ReviewDayV1"),
        describe::<ScopeHeader>("ScopeHeader"),
        describe::<ScopeGuardsV3>("ScopeGuardsV3"),
        describe::<GuardTarget>("GuardTarget"),
        describe::<ScopeEntry>("ScopeEntry"),
        describe::<ScopeLimit>("ScopeLimit"),
        describe::<ScopeDefaultsHeader>("ScopeDefaultsHeader"),
        describe::<LabelsHeaderV1>("LabelsHeaderV1"),
        describe::<KindV1>("KindV1"),
        describe::<LabelV1>("LabelV1"),
        describe::<GuardClaimHeadV3>("GuardClaimHeadV3"),
        describe::<GuardStepV3>("GuardStepV3"),
        describe::<ScheduleHeadV1>("ScheduleHeadV1"),
        describe::<ResultPointerV1>("ResultPointerV1"),
        describe::<AccountMetaV1>("AccountMetaV1"),
        describe::<MoreAccountsHeaderV1>("MoreAccountsHeaderV1"),
        describe::<RefusedHeaderV1>("RefusedHeaderV1"),
        describe::<RunFirstHeaderV1>("RunFirstHeaderV1"),
        describe::<RunFirstInputV1>("RunFirstInputV1"),
        describe::<BuiltHeaderV1>("BuiltHeaderV1"),
        describe::<IndexedHeaderV1>("IndexedHeaderV1"),
        describe::<IndexedMetaV1>("IndexedMetaV1"),
        describe::<BuilderPinV1>("BuilderPinV1"),
        describe::<ChainedInputV1>("ChainedInputV1"),
    ]
    .join("\n")
}

#[test]
fn the_stored_layouts_match_their_snapshot() {
    assert_eq!(layouts(), SNAPSHOT, "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`");
}

#[test]
#[ignore = "writes the layout snapshot"]
fn bless_the_stored_layouts_snapshot() {
    std::fs::write(SNAPSHOT_PATH, layouts()).unwrap();
}
