//! The circuit document (`DESIGN.md`, 4.17): what a shielded recipe's spender proves with. It pins
//! the proving keys and the prover module by hash, and lists where to fetch them. The bytes stay off
//! chain, because a wrong key only makes a proof that fails.

use crate::limits::{MAX_DOCUMENT_NAME, SOURCES};
use crate::wire::code::wire_code;
use crate::wire::document::{CheckedPart, DocumentView, NamedPart};
use crate::wire::{Checked, DocumentHeaderV1, DocumentIdV1, Reserved};
use crate::{document, ShieldedProtocol, SpecError, Table, Text};

wire_code! {
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
    pub enum ProofSystem {
        Groth16Bn254 = 1,
    }
}

/// A circuit. This struct is the fixed part as it is stored. `layout.txt` beside it lists
/// each field's offset and size, and a test keeps the two equal.
#[document(kind = Circuit)]
pub struct CircuitDoc {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    /// The name of the circuit. The id holds only its hash.
    #[text(max = MAX_DOCUMENT_NAME)]
    pub name: Text,
    /// The protocol whose spends the circuit proves. The planner refuses a circuit whose protocol is
    /// not the protocol of the shielded recipe.
    pub protocol: Checked<ShieldedProtocol, 1>,
    pub proof_system: Checked<ProofSystem, 1>,
    /// The SHA-256 of the proving key set: each key's name, a zero byte, and the key's SHA-256,
    /// sorted by name.
    pub proving_keys: [u8; 32],
    /// The SHA-256 of the WebAssembly prover, or zeros while the protocol has none.
    pub module: [u8; 32],
    /// URLs that serve the keys and the module, as pool ranges.
    #[table(max = SOURCES, held)]
    pub sources: Table<Text>,
    pub reserved: Reserved<8>,
}

/// A circuit document that `parse` validated, borrowed from its bytes.
pub type Circuit<'a> = DocumentView<'a, CircuitDoc>;

impl CheckedPart for CircuitDoc {
    fn validate(circuit: &Circuit<'_>) -> Result<(), SpecError> {
        circuit.check_layout()?;
        crate::wire::name::check_id_part(circuit.name()?)?;
        circuit.protocol()?;
        circuit.proof_system()?;

        circuit.sources()?.iter().try_for_each(|source| circuit.text(*source).map(|_| ()))
    }
}

impl NamedPart for CircuitDoc {
    fn id(&self) -> &DocumentIdV1 {
        &self.id
    }

    fn name(&self) -> Text {
        self.name
    }
}

impl<'a> Circuit<'a> {
    pub fn protocol(&self) -> Result<ShieldedProtocol, SpecError> {
        self.fixed().protocol.get()
    }

    pub fn proof_system(&self) -> Result<ProofSystem, SpecError> {
        self.fixed().proof_system.get()
    }

    pub fn proving_keys(&self) -> &'a [u8; 32] {
        &self.fixed().proving_keys
    }

    /// `None` while the protocol has no WebAssembly prover.
    pub fn module(&self) -> Option<&'a [u8; 32]> {
        (self.fixed().module != [0; 32]).then_some(&self.fixed().module)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::wire::{describe, Builder};

    const SNAPSHOT: &str = include_str!("layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/circuit/layout.txt");

    /// A circuit with `proof_system`, named `name`, and no sources.
    fn circuit(name: &[u8], proof_system: u8) -> std::vec::Vec<u8> {
        let builder = Builder::<CircuitDoc> {
            id: DocumentIdV1::default(),
            name: Text::new(0, u16::try_from(name.len()).unwrap()),
            protocol: Checked::new(ShieldedProtocol::PrivacyRings),
            proof_system: Checked::from_bytes([proof_system]),
            proving_keys: [0; 32],
            module: [0; 32],
            sources: &[],
            pool: name,
        };

        builder.build().unwrap()
    }

    /// `parse` runs the circuit's own checks.
    #[test]
    fn parse_refuses_a_circuit_that_fails_its_checks() {
        let circuit_of = |name: &[u8], proof_system| Circuit::parse(&circuit(name, proof_system)).map(|_| ());

        assert_eq!(circuit_of(b"rings", 1), Ok(()));
        assert_eq!(circuit_of(b"rings", 9), Err(SpecError::BadCode));
        assert!(circuit_of(b"Not An Id", 1).is_err());
    }

    /// A change to the layout changes which circuits parse, so the snapshot pins it.
    #[test]
    fn the_layout_matches_its_snapshot() {
        let layout = describe(CircuitDoc::LAYOUT);

        assert_eq!(layout, SNAPSHOT, "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`");
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(CircuitDoc::LAYOUT)).unwrap();
    }
}
