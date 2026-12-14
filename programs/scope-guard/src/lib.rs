use anchor_lang::prelude::*;
use sdp_intents_spec::cluster::Cluster;
use sdp_intents_spec::scope::{GUARD_AFTER, GUARD_BEFORE};

mod admin;
mod authenticate;
mod breaker;
mod code;
pub mod error;
mod holdings;
mod hooks;
pub mod state;
pub use breaker::interface_key;
pub use code::{CloseAuthority, MintMode, TokenKind};
pub use error::GuardError;

#[cfg(all(feature = "devnet", feature = "mainnet"))]
compile_error!("Select one cluster: `devnet` or `mainnet`.");
#[cfg(feature = "devnet")]
pub(crate) const CLUSTER: Cluster = Cluster::Devnet;
#[cfg(feature = "mainnet")]
pub(crate) const CLUSTER: Cluster = Cluster::Mainnet;
// A build without a cluster feature uses the mainnet Vector address. A deployed program must not use it.
#[cfg(not(any(feature = "devnet", feature = "mainnet")))]
pub(crate) const CLUSTER: Cluster = Cluster::Localnet;

/// The address on every cluster, which `devnet/programs.json` names and ship checks.
pub const ID: Address = Address::from_str_const("3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm");

pub const CONFIGURE: &[u8; 8] = b"ScopeCfg";
pub const REGISTER: &[u8; 8] = b"ScopeReg";
pub const SCHEDULE: &[u8; 8] = b"ScopeSch";
pub const CANCEL: &[u8; 8] = b"ScopeCan";

extern crate alloc;

pinocchio::entrypoint!(entry);

fn entry(program: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
    if program != &ID {
        return Err(ProgramError::IncorrectProgramId);
    }

    let (opcode, data) = data.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;

    match (opcode, data) {
        (CONFIGURE, data) => admin::configure(accounts, data),
        (REGISTER, []) => admin::register(accounts),
        (SCHEDULE, data) => admin::schedule(accounts, data),
        (CANCEL, digest) => admin::cancel(accounts, digest),
        (&GUARD_BEFORE, []) => hooks::before(accounts),
        (&GUARD_AFTER, []) => hooks::after(accounts),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
