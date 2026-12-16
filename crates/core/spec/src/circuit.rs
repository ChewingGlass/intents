//! The circuit document (`DESIGN.md`, 4.17): what a shielded recipe's spender proves with. It pins
//! the proving keys and the prover module by hash, and lists where to fetch them. The bytes stay off
//! chain, because a wrong key only makes a proof that fails.

use bytemuck::{Pod, Zeroable};

use crate::code::wire_code;
use crate::document::{CheckedPart, DocumentView, FixedPart, NamedPart};
use crate::layout::Checked;
use crate::{DocumentHeaderV1, DocumentIdV1, DocumentKind, PoolRefV1, ShieldedProtocol, SpecError, Table, Text};

wire_code! {
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
    pub enum ProofSystem {
        Groth16Bn254 = 1,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct CircuitDocV1 {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    pub name: Text,
    pub protocol: Checked<ShieldedProtocol, 1>,
    pub proof_system: Checked<ProofSystem, 1>,
    /// The SHA-256 of the proving key set: each key's name, a zero byte, and the key's SHA-256,
    /// sorted by name.
    pub proving_keys: [u8; 32],
    /// The SHA-256 of the WebAssembly prover, or zeros while the protocol has none.
    pub module: [u8; 32],
    /// URLs that serve the keys and the module, as pool ranges.
    pub sources: Table<Text>,
    pub pool: PoolRefV1,
}

/// A circuit document that `parse` validated, borrowed from its bytes.
pub type Circuit<'a> = DocumentView<'a, CircuitDocV1>;

impl FixedPart for CircuitDocV1 {
    const KIND: DocumentKind = DocumentKind::Circuit;

    fn pool(&self) -> PoolRefV1 {
        self.pool
    }
}

impl CheckedPart for CircuitDocV1 {
    fn validate(circuit: &Circuit<'_>) -> Result<(), SpecError> {
        crate::name::check_id_part(circuit.name()?)?;
        circuit.protocol()?;
        circuit.proof_system()?;

        circuit.sources()?.iter().try_for_each(|source| circuit.text(*source).map(|_| ()))
    }
}

impl NamedPart for CircuitDocV1 {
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

    pub fn sources(&self) -> Result<&'a [Text], SpecError> {
        self.table(self.fixed().sources)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    /// A circuit with `proof_system`, named `name`, and no sources.
    fn circuit(name: &[u8], proof_system: u8) -> std::vec::Vec<u8> {
        let fixed_len = core::mem::size_of::<CircuitDocV1>();
        let total = fixed_len.checked_add(name.len()).unwrap();
        let len = |value: usize| crate::PodU16::new(u16::try_from(value).unwrap());
        let fixed = CircuitDocV1 {
            header: DocumentHeaderV1::new(DocumentKind::Circuit, total).unwrap(),
            name: Text::new(0, u16::try_from(name.len()).unwrap()),
            protocol: Checked::new(ShieldedProtocol::PrivacyRings),
            proof_system: Checked::from_bytes([proof_system]),
            sources: Table::new(u16::try_from(fixed_len).unwrap(), 0),
            pool: PoolRefV1 { offset: len(fixed_len), len: len(name.len()) },
            ..Default::default()
        };

        [bytemuck::bytes_of(&fixed), name].concat()
    }

    /// `parse` runs the circuit's own checks.
    #[test]
    fn parse_refuses_a_circuit_that_fails_its_checks() {
        let circuit_of = |name: &[u8], proof_system| Circuit::parse(&circuit(name, proof_system)).map(|_| ());

        assert_eq!(circuit_of(b"rings", 1), Ok(()));
        assert_eq!(circuit_of(b"rings", 9), Err(SpecError::BadCode));
        assert!(circuit_of(b"Not An Id", 1).is_err());
    }

    #[test]
    fn layout_is_pinned() {
        assert_eq!(core::mem::size_of::<CircuitDocV1>(), 8 + 70 + 4 + 2 + 64 + 3 + 4);
    }
}
