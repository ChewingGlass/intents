//! The upgradeable loader's address, and its account states from `intents_spec::loader`.

use pinocchio::address::Address;

pub use intents_spec::loader::{
    buffer_authority, program_data_authority, state, BUFFER, BUFFER_HEADER, PROGRAM, PROGRAM_DATA,
};

/// `BPFLoaderUpgradeab1e11111111111111111111111`.
pub const LOADER: Address = Address::new_from_array(intents_spec::loader::LOADER.0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_is_the_upgradeable_loader() {
        assert_eq!(LOADER, "BPFLoaderUpgradeab1e11111111111111111111111".parse::<Address>().unwrap());
    }
}
