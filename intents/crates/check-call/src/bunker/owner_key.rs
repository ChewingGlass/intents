//! The key account of an owner, as a client reads it. The bunker owns it at the PDA of
//! `"owner-key"`, the kind and the owner, which is an Ed25519 key or the SHA-256 of a stored key.
//! After the key, it lists the bunkers of the owner ([`owned_bunkers`]).

pub use sdp_intents_bunker_text::owned_bunkers;
use sdp_intents_bunker_text::{stored_key_owner, OwnerKey, OwnerKeyError, OwnerKeyLayout, OWNER_KEY_SEED};
use sdp_intents_owner_schemes::{OwnerKind, StoredKeyScheme};
use sdp_intents_planner::{Budget, Instruction, Transaction};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::{AccountRole, Address};

use super::{meta, BUNKER_PROGRAM, SYSTEM_PROGRAM};

/// One instruction can grow an account by at most this many bytes.
const MAX_ACCOUNT_GROWTH: usize = 10_240;
/// The bunker program holds about 0.8 MB, and the key account about 22 KB.
const REGISTER_KEY_LOADED_DATA: u32 = 4 * 1024 * 1024;
/// The three calls of an ML-DSA-44 registration measured about 1.09M CU.
const REGISTER_KEY_UNITS: u32 = 1_400_000;

pub fn owner_key_address<S: StoredKeyScheme>(owner: &Address) -> Result<Address, String> {
    key_account_address(S::KIND.try_into().map_err(|_| "the scheme names no owner kind")?, owner)
}

/// The key account of `owner` of `kind`, which lists the owner's bunkers. `open` creates it for an
/// Ed25519 owner, whose key it does not store.
pub fn key_account_address(kind: OwnerKind, owner: &Address) -> Result<Address, String> {
    let program = solana_address::Address::new_from_array(BUNKER_PROGRAM.0);

    solana_address::Address::try_find_program_address(&[OWNER_KEY_SEED, &[kind.get()], &owner.0], &program)
        .map(|(address, _)| Address(address.to_bytes()))
        .ok_or_else(|| "the owner's key account has no program address".to_owned())
}

/// The `register_key` calls that write the key account of `public_key` from nothing, in one
/// transaction. The first call creates the account with the key, and each later call grows it.
pub fn register_key_transaction<S: StoredKeyScheme>(payer: Address, public_key: &[u8]) -> Result<Transaction, String> {
    if public_key.len() != S::PUBLIC_KEY_LEN {
        return Err(format!("the public key is not {} bytes", S::PUBLIC_KEY_LEN));
    }

    let owner = Address(stored_key_owner(public_key));
    let key_account = owner_key_address::<S>(&owner)?;
    let calls = OwnerKeyLayout::<S>::LEN.div_ceil(MAX_ACCOUNT_GROWTH);
    let call = |key: &[u8]| -> Result<Instruction, String> {
        let key_len = u32::try_from(key.len()).map_err(|_| "the public key is too long")?;
        let data = [&instruction_discriminator("register_key")[..], &[S::KIND], &owner.0, &key_len.to_le_bytes(), key];

        Ok(Instruction {
            program: BUNKER_PROGRAM,
            accounts: vec![
                meta(payer, AccountRole::WritableSigner),
                meta(key_account, AccountRole::Writable),
                meta(SYSTEM_PROGRAM, AccountRole::Readonly),
            ],
            data: data.concat(),
        })
    };
    let instructions = std::iter::once(call(public_key))
        .chain(std::iter::repeat_with(|| call(&[])).take(calls.saturating_sub(1)))
        .collect::<Result<_, _>>()?;

    Ok(Transaction {
        fee_payer: payer,
        priority_fee_lamports: 0,
        budget: Budget {
            compute_unit_limit: REGISTER_KEY_UNITS,
            heap_size: 32 * 1024,
            loaded_accounts_data_size_limit: REGISTER_KEY_LOADED_DATA,
        },
        instructions,
    })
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

        let (ed25519, _) = solana_address::Address::find_program_address(&[b"owner-key", &[0], &[7; 32]], &program);
        assert_eq!(key_account_address(OwnerKind::Ed25519, &owner), Ok(Address(ed25519.to_bytes())));
    }

    /// The first call carries the key, and the two calls after it grow the account to its full
    /// 21,864 bytes. Each call is `RegisterKeyArgs`: the kind, the key's hash and the key slice.
    #[test]
    fn an_ml_dsa_44_registration_is_three_calls_to_the_key_account() {
        let (payer, key) = (Address([2; 32]), [9; 1_312]);
        let owner = Address(stored_key_owner(&key));
        let transaction = register_key_transaction::<MlDsa44>(payer, &key).unwrap();
        let discriminator = instruction_discriminator("register_key");

        let [first, second, third] = transaction.instructions.as_slice() else { panic!("three calls") };
        assert_eq!(first.data, [&discriminator[..], &[1], &owner.0, &1_312u32.to_le_bytes(), &key].concat());
        assert_eq!(second.data, [&discriminator[..], &[1], &owner.0, &[0; 4]].concat());
        assert_eq!(second, third);
        assert_eq!(first.accounts[0], meta(payer, AccountRole::WritableSigner));
        assert_eq!(first.accounts[1].address, owner_key_address::<MlDsa44>(&owner).unwrap());
        assert_eq!(transaction.fee_payer, payer);
        assert!(register_key_transaction::<MlDsa44>(payer, &key[1..]).is_err());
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
