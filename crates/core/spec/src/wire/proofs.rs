//! Kani harnesses: for symbolic bytes, a table read, a read of a counted tail, the derived accessors of each kind, and
//! `parse_published` never panic, and each returns only a slice inside the
//! bytes. The derived code of every kind is the same bounds-checked slice code, so these harnesses
//! cover its shape. Each stored enum reads each value from one encoding only.

use bytemuck::{CheckedBitPattern, NoUninit};

use super::{Checked, Table, Text};
use crate::wire::region::Region;
use crate::{
    AddressSource, Applies, Circuit, CircuitDoc, ComputeNode, Display, Encoding, EventType, Implementation,
    ImplementationDoc, InputOrOutput, InputSource, InstructionV1, Intent, IntentCheckV1, IntentDoc, Interface,
    InterfaceDoc, InterfaceReadV1, LandedSource, NameAddress, PostCondition, ProofSystem, RecipeKind, Segment,
    ShieldedProtocol, ValueRef, ValueType,
};

/// A read of `N` symbolic bytes as an `E` never panics, and a value that it reads writes back the
/// same bytes, so one value has one encoding.
fn check_one_encoding<E: CheckedBitPattern + NoUninit + PartialEq, const N: usize>() {
    let bytes: [u8; N] = kani::any();

    if let Ok(value) = Checked::<E, N>::from_bytes(bytes).get() {
        assert!(Checked::<E, N>::new(value).to_bytes() == bytes);
    }
}

#[kani::proof]
fn each_stored_enum_has_one_encoding() {
    check_one_encoding::<ValueType, 2>();
    check_one_encoding::<ValueRef, 2>();
    check_one_encoding::<Display, 3>();
    check_one_encoding::<InputSource, 7>();
    check_one_encoding::<InputOrOutput, 2>();
    check_one_encoding::<PostCondition, 9>();
    check_one_encoding::<RecipeKind, 1>();
    check_one_encoding::<Encoding, 1>();
    check_one_encoding::<AddressSource, 7>();
    check_one_encoding::<Applies, 13>();
    check_one_encoding::<crate::InputRef, 2>();
    check_one_encoding::<NameAddress, 5>();
    check_one_encoding::<Segment, 8>();
    check_one_encoding::<ComputeNode, 9>();
    check_one_encoding::<EventType, 2>();
    check_one_encoding::<LandedSource, 6>();
    check_one_encoding::<ShieldedProtocol, 1>();
    check_one_encoding::<ProofSystem, 1>();
}

/// The bytes that `found` holds lie inside `bytes`.
fn assert_inside<T: NoUninit>(found: &[T], bytes: &[u8]) {
    let (found, bytes) = (bytemuck::cast_slice::<T, u8>(found).as_ptr_range(), bytes.as_ptr_range());

    assert!(bytes.start <= found.start && found.end <= bytes.end);
}

fn check<T: NoUninit>(read: Result<&[T], crate::SpecError>, bytes: &[u8]) {
    if let Ok(found) = read {
        assert_inside(found, bytes);
    }
}

#[kani::proof]
fn a_table_read_stays_inside_the_bytes() {
    let bytes: [u8; 64] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let region = bytes.get(..len).unwrap_or_default();
    let table = Table::<IntentCheckV1>::new(kani::any(), kani::any());

    check(Region::new(region).table(table), region);
}

#[kani::proof]
fn a_counted_tail_stays_inside_the_bytes() {
    let bytes: [u8; 64] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let region = bytes.get(..len).unwrap_or_default();

    check(Region::new(region).counted_tail::<IntentCheckV1>(kani::any()), region);
}

const INTERFACE_LEN: usize = core::mem::size_of::<InterfaceDoc>() + 16;

#[kani::proof]
#[kani::unwind(64)]
fn the_interface_accessors_stay_inside_the_bytes() {
    let bytes: [u8; INTERFACE_LEN] = kani::any();
    let Ok(interface) = Interface::parse_published(&bytes) else { return };
    let read: InterfaceReadV1 = bytemuck::cast(kani::any::<[u8; 80]>());

    check(interface.inputs(), &bytes);
    check(interface.outputs(), &bytes);
    check(interface.post_conditions(), &bytes);
    check(interface.addresses(), &bytes);
    check(interface.literals(), &bytes);
    check(interface.input_sources(), &bytes);
    check(interface.input_kinds(), &bytes);
    check(interface.landed_outputs(), &bytes);
    check(interface.reads(), &bytes);
    check(interface.read_inputs(&read), &bytes);
    check(interface.keywords(), &bytes);
    check(interface.output_intent_sources(), &bytes);
    check(interface.intent_checks(), &bytes);
    check(interface.text(Text::from_bytes(kani::any())), &bytes);
}

#[kani::proof]
#[kani::unwind(64)]
fn the_interface_layout_check_never_panics() {
    let bytes: [u8; INTERFACE_LEN] = kani::any();
    let Ok(interface) = Interface::parse_published(&bytes) else { return };

    let _ = interface.check_layout();
}

const IMPLEMENTATION_LEN: usize = core::mem::size_of::<ImplementationDoc>() + 16;

#[kani::proof]
#[kani::unwind(64)]
fn the_implementation_accessors_stay_inside_the_bytes() {
    let bytes: [u8; IMPLEMENTATION_LEN] = kani::any();
    let Ok(implementation) = Implementation::parse_published(&bytes) else { return };
    let instruction: InstructionV1 = bytemuck::cast(kani::any::<[u8; 5]>());

    check(implementation.applies_checks(), &bytes);
    check(implementation.implementation_post_conditions(), &bytes);
    check(implementation.implementation_addresses(), &bytes);
    check(implementation.accounts(), &bytes);
    check(implementation.seeds(), &bytes);
    check(implementation.instructions(), &bytes);
    check(implementation.instruction_accounts(&instruction), &bytes);
    check(implementation.instruction_segments(&instruction), &bytes);
    check(implementation.implementation_literals(), &bytes);
    check(implementation.names(), &bytes);
    check(implementation.computed_outputs(), &bytes);
    check(implementation.implementation_inputs(), &bytes);
    check(implementation.text(Text::from_bytes(kani::any())), &bytes);
}

#[kani::proof]
#[kani::unwind(64)]
fn the_implementation_layout_check_never_panics() {
    let bytes: [u8; IMPLEMENTATION_LEN] = kani::any();
    let Ok(implementation) = Implementation::parse_published(&bytes) else { return };

    let _ = implementation.check_layout();
}

const INTENT_LEN: usize = core::mem::size_of::<IntentDoc>() + 16;

#[kani::proof]
#[kani::unwind(64)]
fn the_intent_accessors_stay_inside_the_bytes() {
    let bytes: [u8; INTENT_LEN] = kani::any();
    let Ok(intent) = Intent::read(&bytes) else { return };

    check(intent.intent_inputs(), &bytes);
    check(intent.input(super::Index::new(kani::any())), &bytes);
    check(intent.text(Text::from_bytes(kani::any())), &bytes);
}

#[kani::proof]
#[kani::unwind(64)]
fn the_intent_layout_check_never_panics() {
    let bytes: [u8; INTENT_LEN] = kani::any();
    let Ok(intent) = Intent::read(&bytes) else { return };

    let _ = intent.check_layout();
}

const CIRCUIT_LEN: usize = core::mem::size_of::<CircuitDoc>() + 16;

#[kani::proof]
#[kani::unwind(64)]
fn the_circuit_accessors_stay_inside_the_bytes() {
    let bytes: [u8; CIRCUIT_LEN] = kani::any();
    let Ok(circuit) = Circuit::read(&bytes) else { return };

    check(circuit.sources(), &bytes);
    check(circuit.name(), &bytes);
    check(circuit.text(Text::from_bytes(kani::any())), &bytes);
}

#[kani::proof]
#[kani::unwind(64)]
fn the_circuit_layout_check_never_panics() {
    let bytes: [u8; CIRCUIT_LEN] = kani::any();
    let Ok(circuit) = Circuit::read(&bytes) else { return };

    let _ = circuit.check_layout();
}
