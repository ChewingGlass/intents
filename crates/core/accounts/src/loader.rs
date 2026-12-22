//! The upgradeable loader's address, and its account states from `intents_spec::chain::loader`.

use pinocchio::account::AccountView;
use pinocchio::address::Address;

use crate::account::{AccountKind, ProgramAccount};

pub use intents_spec::chain::loader::{
    buffer_authority, program_data_address, program_data_authority, program_data_slot, state, BUFFER, BUFFER_HEADER,
    PROGRAM, PROGRAM_DATA,
};

/// `BPFLoaderUpgradeab1e11111111111111111111111`.
pub const LOADER: Address = Address::new_from_array(intents_spec::chain::loader::LOADER.0);

/// A program that the upgradeable loader runs.
pub struct UpgradeableProgram;

impl AccountKind for UpgradeableProgram {
    #[allow(clippy::disallowed_methods, reason = "this is the typed loader, and `Program<T>` names one program")]
    fn matches(account: &AccountView) -> bool {
        // allow-account-check: this is the typed loader
        account.executable() && account.owned_by(&LOADER)
    }
}

/// The account in which the upgradeable loader stores a program's upgrade authority.
pub struct ProgramData;

impl ProgramAccount for ProgramData {
    const OWNER: Address = LOADER;
    const DISCRIMINATOR: &'static [u8] = &PROGRAM_DATA.to_le_bytes();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_is_the_upgradeable_loader() {
        assert_eq!(LOADER, "BPFLoaderUpgradeab1e11111111111111111111111".parse::<Address>().unwrap());
    }
}
