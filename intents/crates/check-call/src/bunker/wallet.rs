use sdp_intents_planner::{Budget, Instruction, Transaction};
use sdp_intents_registry_client::{account_discriminator, instruction_discriminator};
use sdp_intents_spec::{AccountRole, Address};

use super::{addresses, meta, open_instruction, verify_units, OwnerKind, SignedOpen, BUNKER_PROGRAM, SYSTEM_PROGRAM};

pub const WALLET_LOOKUP_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_WALLET_LOOKUP_SEED;

pub fn wallet_lookup_address(vault: &Address) -> Result<Address, String> {
    solana_address::Address::try_find_program_address(
        &[WALLET_LOOKUP_SEED, &vault.0],
        &solana_address::Address::new_from_array(BUNKER_PROGRAM.0),
    )
    .map(|(address, _)| Address(address.to_bytes()))
    .ok_or_else(|| "the vault has no wallet lookup address".to_owned())
}

pub fn wallet_maximum(data: &[u8]) -> Option<super::MessageAge> {
    sdp_intents_bunker_text::WalletPolicy::parse(data).ok().map(|policy| policy.maximum())
}

pub fn wallet_lookup_owner(data: &[u8]) -> Option<Address> {
    sdp_intents_bunker_text::WalletPolicy::parse(data).ok().map(|policy| policy.owner())
}

/// The program data that a registration loads counts toward its loaded data. The bunker program
/// holds about 0.8 MB, and `open` also calls the registry, which holds about 1.2 MB.
const REGISTRATION_LOADED_DATA: u32 = 4 * 1024 * 1024;

/// The registration of `owner`'s wallet, after the `open` that `open` signs when the bunker is not
/// open yet.
pub fn wallet_registration_transaction(
    payer: Address,
    owner: &Address,
    open: Option<&SignedOpen<'_>>,
) -> Result<Transaction, String> {
    let verification = open.map_or(0, |open| verify_units(open.kind));

    Ok(Transaction {
        fee_payer: payer,
        priority_fee_lamports: 0,
        budget: Budget {
            compute_unit_limit: verification.saturating_add(200_000),
            heap_size: 32 * 1024,
            loaded_accounts_data_size_limit: REGISTRATION_LOADED_DATA,
        },
        instructions: wallet_registration(&payer, owner, open)?,
    })
}

pub fn wallet_registration(
    payer: &Address,
    owner: &Address,
    open: Option<&SignedOpen<'_>>,
) -> Result<Vec<Instruction>, String> {
    let addresses = addresses(owner)?;
    let register = Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![
            meta(*payer, AccountRole::WritableSigner),
            meta(addresses.bunker, AccountRole::Readonly),
            meta(addresses.vault, AccountRole::Readonly),
            meta(wallet_lookup_address(&addresses.vault)?, AccountRole::Writable),
            meta(SYSTEM_PROGRAM, AccountRole::Readonly),
        ],
        data: instruction_discriminator("register_wallet").to_vec(),
    };

    Ok(match open {
        None => vec![register],
        Some(open) => vec![open_instruction(payer, owner, &addresses, open)?, register],
    })
}

pub fn bunker_owner(data: &[u8]) -> Option<Address> {
    Some(Address(*bunker_header(data)?.first_chunk::<32>()?))
}

/// The kind of the bunker's owner, or `None` for bytes that are not a bunker's or a kind that this
/// crate does not know.
pub fn bunker_owner_kind(data: &[u8]) -> Option<OwnerKind> {
    let kind = *bunker_header(data)?.get(sdp_intents_bunker_text::BUNKER_OWNER_KIND_OFFSET)?;

    OwnerKind::try_from(kind).ok()
}

/// A bunker account's data after its discriminator.
fn bunker_header(data: &[u8]) -> Option<&[u8]> {
    let entries = sdp_intents_bunker_text::StoredScope::parse(data)?.entries.len();
    if Some(data.len()) != sdp_intents_bunker_text::bunker_account_len(entries)
        || data.get(..8)? != account_discriminator(super::BUNKER_ACCOUNT)
    {
        return None;
    }

    data.get(8..)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lookup_binds_its_version_owner_and_reserved_bytes() {
        assert_eq!(WALLET_LOOKUP_SEED, b"wallet");
        assert_eq!(sdp_intents_bunker_text::WALLET_LOOKUP_DISCRIMINATOR, account_discriminator("WalletLookupV1"));
        let owner = Address([3; 32]);
        let mut data = [account_discriminator("WalletLookupV1").as_slice(), &[1], &owner.0, &[255], &[0; 6]].concat();
        assert_eq!(wallet_lookup_owner(&data), Some(owner));
        data[46] = 1;
        assert_eq!(wallet_lookup_owner(&data), None);
        data[46] = 0;
        data[8] = 2;
        assert_eq!(wallet_lookup_owner(&data), None);
    }

    /// The kind sits after the owner and the version, and a byte that names no kind reads as none.
    #[test]
    fn the_bunker_records_its_owners_kind() {
        let owner = Address([3; 32]);
        let mut data = vec![0; sdp_intents_bunker_text::bunker_account_len(0).unwrap()];
        data[..8].copy_from_slice(&account_discriminator(super::super::BUNKER_ACCOUNT));
        data[8..40].copy_from_slice(&owner.0);
        assert_eq!(bunker_owner(&data), Some(owner));
        assert_eq!(bunker_owner_kind(&data), Some(OwnerKind::Ed25519));

        data[8 + 33] = 1;
        assert_eq!(bunker_owner_kind(&data), Some(OwnerKind::MlDsa44));
        data[8 + 33] = 2;
        assert_eq!(bunker_owner_kind(&data), None);
        assert_eq!(bunker_owner_kind(&data[..40]), None);
    }

    /// The open names the owner's kind and key account, and ends with the owner's envelope and
    /// signature. Its budget covers the verification of its kind.
    #[test]
    fn the_open_carries_the_owners_kind_key_account_and_signature() {
        use super::super::{owner_key_address, MlDsa44, TextSignature};
        use sdp_intents_owner_schemes::OwnerSignature;

        let (payer, owner) = (Address([2; 32]), Address([3; 32]));
        let signature = [7; 2_420];
        let signed = TextSignature::of_text(OwnerSignature::new(1, &signature));
        let open = SignedOpen { kind: OwnerKind::MlDsa44, signature: signed };
        let transaction = wallet_registration_transaction(payer, &owner, Some(&open)).unwrap();
        let (opening, register) = (&transaction.instructions[0], &transaction.instructions[1]);

        let expected = [&instruction_discriminator("open")[..], &owner.0, &[1], &signed.tail().unwrap()].concat();
        assert_eq!(opening.data, expected);
        assert_eq!(opening.accounts[7].address, owner_key_address::<MlDsa44>(&owner).unwrap());
        assert_eq!(register.data, instruction_discriminator("register_wallet"));
        assert_eq!(transaction.budget.compute_unit_limit, 500_000);

        let registered = wallet_registration_transaction(payer, &owner, None).unwrap();
        assert_eq!(registered.instructions.len(), 1);
        assert_eq!(registered.budget.compute_unit_limit, 200_000);
    }
}
