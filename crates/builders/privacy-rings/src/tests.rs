use super::*;

/// The `circuit` that `definitions` pins for Privacy Rings. A new key set changes it, and
/// each shielded implementation then needs a new version.
const DEFINITIONS_KEY_SET: &str = "e19699018bbf0b7bf1f5b42ea2944498a981c119400a7c4b53d0884460136cbe";

#[test]
fn the_definitions_pin_this_key_set() {
    let digest: String = proving_key_set().iter().map(|byte| format!("{byte:02x}")).collect();

    assert_eq!(digest, DEFINITIONS_KEY_SET);
}
