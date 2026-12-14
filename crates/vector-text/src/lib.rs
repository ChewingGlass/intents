//! Text authorization for the Vector program.
#![no_std]

extern crate alloc;

mod account;
mod args;
mod cancel;
#[cfg(not(target_os = "solana"))]
pub mod client;
mod compact;
mod error;
mod flow;
mod mldsa44;
mod pause;
mod relay;
mod shape;
mod signature_buffer;
mod span;
mod text;
mod verify;

pub mod passthrough;

use pinocchio::{error::ProgramError, AccountView, Address, ProgramResult};

pub use error::VectorTextError;
pub use flow::{BEGIN_FLOW_STEP, FLOW_INVOCATION};
pub use mldsa44::{TextMlDsa44, PREPARED_KEY_PADDING};
pub use text::{vector_cancel_message, vector_message_suffix, vector_relay_message};
pub use vector_signer::ID as VECTOR_ID;
pub use verify::{SignatureLocation, TextEd25519, TextScheme};

pub use sdp_intents_spec::cluster::Cluster;

struct Deployment<'a> {
    verifier: &'a Address,
    vector: &'a Address,
    cluster: Cluster,
}

pub fn process_instruction<S: TextScheme>(
    program: &Address,
    cluster: Cluster,
    accounts: &mut [AccountView],
    data: &[u8],
) -> ProgramResult {
    let vector = Address::new_from_array(cluster.vector().0);
    let deployment = Deployment { verifier: program, vector: &vector, cluster };

    match (data, accounts) {
        ([], [vector]) => verify::expand::<S>(&deployment, vector),
        ([0, args @ ..], accounts) => verify::verify::<S>(&deployment, accounts, args),
        ([0x80..=0x84, ..], accounts) => pause::process(program, accounts, data),
        ([0x85..=0x87, ..], accounts) => match S::SIGNATURE {
            SignatureLocation::Buffer(size) => signature_buffer::process(program, size, accounts, data),
            SignatureLocation::Inline(_) => Err(ProgramError::InvalidInstructionData),
        },
        ([BEGIN_FLOW_STEP, args @ ..], accounts) => flow::begin::<S>(&deployment, accounts, args),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mainnet_vector_address_is_the_signer_crate_address() {
        assert_eq!(Address::new_from_array(Cluster::Mainnet.vector().0), VECTOR_ID);
        assert_eq!(Cluster::Localnet.vector(), Cluster::Mainnet.vector());
    }

    #[test]
    fn the_network_text_names_each_cluster() {
        for cluster in [Cluster::Localnet, Cluster::Devnet, Cluster::Mainnet] {
            assert_eq!(cluster.network(), sdp_intents_render::network_name(cluster.name()));
        }
    }
}
