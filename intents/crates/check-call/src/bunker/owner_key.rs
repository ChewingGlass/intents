//! The key account of an owner whose kind stores its key, as a client reads it. The bunker owns it
//! at the PDA of `"owner-key"`, the kind and the owner, which is the SHA-256 of the key.

use sdp_intents_bunker_text::{OwnerKey, OwnerKeyError, OWNER_KEY_SEED};
use sdp_intents_owner_schemes::StoredKeyScheme;
use sdp_intents_spec::Address;

use super::BUNKER_PROGRAM;

pub fn owner_key_address<S: StoredKeyScheme>(owner: &Address) -> Result<Address, String> {
    let program = solana_address::Address::new_from_array(BUNKER_PROGRAM.0);

    solana_address::Address::try_find_program_address(&[OWNER_KEY_SEED, &[S::KIND], &owner.0], &program)
        .map(|(address, _)| Address(address.to_bytes()))
        .ok_or_else(|| "the owner's key account has no program address".to_owned())
}

/// The public key in a complete key account of scheme `S`. A host copy of the data may not keep
/// the alignment of the prepared key, so a host verifies with a key that it prepares in memory.
pub fn stored_public_key<S: StoredKeyScheme>(account_data: &[u8]) -> Result<&[u8], OwnerKeyError> {
    OwnerKey::<S>::parse(account_data).map(|key| key.public_key())
}

#[cfg(test)]
mod tests {
    use sdp_intents_bunker_text::OwnerKeyHeaderV1;
    use sdp_intents_owner_schemes::{MlDsa44, OwnerScheme};

    use super::*;

    #[test]
    fn the_key_account_is_the_bunker_pda_of_the_kind_and_the_owner() {
        let owner = Address([7; 32]);
        let program = solana_address::Address::new_from_array(BUNKER_PROGRAM.0);
        let (expected, _) = solana_address::Address::find_program_address(&[b"owner-key", &[1], &[7; 32]], &program);

        assert_eq!(owner_key_address::<MlDsa44>(&owner), Ok(Address(expected.to_bytes())));
    }

    #[test]
    fn only_a_complete_key_account_gives_its_public_key() {
        let mut data = [&OwnerKeyHeaderV1::new(MlDsa44::KIND).to_bytes()[..], &[9; 1_312], &[0; 20_544]].concat();

        assert_eq!(stored_public_key::<MlDsa44>(&data), Ok(&[9; 1_312][..]));
        assert_eq!(stored_public_key::<MlDsa44>(&data[..10_240]), Err(OwnerKeyError::Partial));
        data[1] = 0;
        assert_eq!(stored_public_key::<MlDsa44>(&data), Err(OwnerKeyError::WrongKind));
    }
}
