use pinocchio::{AccountView, Address, ProgramResult};
use sdp_intents_vector_text::{process_instruction, Cluster, TextMlDsa44};

pinocchio::entrypoint!(entry);

#[cfg(all(feature = "devnet", feature = "mainnet"))]
compile_error!("Select one cluster: `devnet` or `mainnet`.");
#[cfg(feature = "devnet")]
const CLUSTER: Cluster = Cluster::Devnet;
/// The devnet address, which `devnet/programs.json` names and ship checks.
#[cfg(feature = "devnet")]
pub const ID: Address = Address::from_str_const("AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa");
#[cfg(feature = "mainnet")]
const CLUSTER: Cluster = Cluster::Mainnet;
// A build without a cluster feature signs `Network: localnet`. A deployed program must not use it.
#[cfg(not(any(feature = "devnet", feature = "mainnet")))]
const CLUSTER: Cluster = Cluster::Localnet;

fn entry(program: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    process_instruction::<TextMlDsa44>(program, CLUSTER, accounts, data)
}
