use sdp_intents_planner::{Budget, Instruction, Transaction};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::{AccountRole, Address};

use super::{
    meta, open_instruction, verify_units, BunkerAccount, BunkerAddresses, BunkerOpen, OwnerKind, BUNKER_PROGRAM,
    SYSTEM_PROGRAM,
};

pub const WALLET_LOOKUP_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_WALLET_LOOKUP_SEED;

pub fn wallet_lookup_address(vault: &Address) -> Result<Address, String> {
    solana_address::Address::try_find_program_address(
        &[WALLET_LOOKUP_SEED, &vault.0],
        &solana_address::Address::new_from_array(BUNKER_PROGRAM.0),
    )
    .map(|(address, _)| Address(address.to_bytes()))
    .ok_or_else(|| "the vault has no wallet lookup address".to_owned())
}

/// The bunker and the vault that a wallet lookup names, or `None` for bytes that are not a lookup.
/// The pair never changes, so a reader can keep it. The owner it must read from the bunker.
pub fn wallet_lookup_vault(data: &[u8]) -> Option<Result<BunkerAddresses, String>> {
    let lookup = sdp_intents_bunker_text::WalletLookup::parse(data).ok()?;

    Some(BunkerAddresses::of(lookup.bunker(), lookup.vault_index()))
}

/// The program data that a registration loads counts toward its loaded data. The bunker program
/// holds about 0.8 MB, and `open` also calls the registry, which holds about 1.2 MB.
const REGISTRATION_LOADED_DATA: u32 = 4 * 1024 * 1024;

/// What a wallet registration does: register the lookup of a vault of an open bunker, or open a
/// bunker and register its default vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalletRegistration<'a> {
    Vault(BunkerAddresses),
    Open(BunkerOpen<'a>),
}

impl WalletRegistration<'_> {
    pub fn addresses(&self) -> Result<BunkerAddresses, String> {
        match self {
            Self::Vault(addresses) => Ok(*addresses),
            Self::Open(open) => BunkerAddresses::opened_by(&open.create_key),
        }
    }

    pub fn open(&self) -> Option<&BunkerOpen<'_>> {
        match self {
            Self::Vault(_) => None,
            Self::Open(open) => Some(open),
        }
    }
}

/// The transaction of `registration`, paid by `payer`. An open also needs the create key's
/// signature.
pub fn wallet_registration_transaction(
    payer: Address,
    registration: &WalletRegistration<'_>,
) -> Result<Transaction, String> {
    let verification = registration.open().map_or(0, |open| verify_units(open.signed.kind));

    Ok(Transaction {
        fee_payer: payer,
        priority_fee_lamports: 0,
        budget: Budget {
            compute_unit_limit: verification.saturating_add(200_000),
            heap_size: 32 * 1024,
            loaded_accounts_data_size_limit: REGISTRATION_LOADED_DATA,
        },
        instructions: wallet_registration(&payer, registration)?,
    })
}

pub fn wallet_registration(payer: &Address, registration: &WalletRegistration<'_>) -> Result<Vec<Instruction>, String> {
    let addresses = registration.addresses()?;
    let register = Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![
            meta(*payer, AccountRole::WritableSigner),
            meta(addresses.bunker, AccountRole::Readonly),
            meta(addresses.vault, AccountRole::Readonly),
            meta(wallet_lookup_address(&addresses.vault)?, AccountRole::Writable),
            meta(SYSTEM_PROGRAM, AccountRole::Readonly),
        ],
        data: [&instruction_discriminator("register_wallet")[..], &[addresses.vault_index]].concat(),
    };

    Ok(match registration.open() {
        None => vec![register],
        Some(open) => vec![open_instruction(payer, open)?, register],
    })
}

pub fn bunker_owner(data: &[u8]) -> Option<Address> {
    BunkerAccount::parse(data).ok().map(|account| account.owner())
}

/// The key that signed the bunker's `open`, whose address seeds the bunker's address.
pub fn bunker_create_key(data: &[u8]) -> Option<Address> {
    BunkerAccount::parse(data).ok().map(|account| account.create_key())
}

/// The kind of the bunker's owner, or `None` for bytes that are not a bunker's or a kind that this
/// crate does not know.
pub fn bunker_owner_kind(data: &[u8]) -> Option<OwnerKind> {
    BunkerAccount::parse(data).ok().map(|account| account.owner_kind())
}

/// The longest lifetime of the owner's texts, which `configure` sets.
pub fn bunker_maximum(data: &[u8]) -> Option<super::MessageAge> {
    BunkerAccount::parse(data).ok().map(|account| account.maximum())
}

#[cfg(test)]
mod tests {
    use sdp_intents_registry_client::account_discriminator;

    use super::super::{owner_key_address, MlDsa44, SignedOpen, TextSignature};
    use super::*;

    #[test]
    fn the_discriminators_are_the_anchor_names() {
        assert_eq!(sdp_intents_bunker_text::BUNKER_DISCRIMINATOR, account_discriminator(super::super::BUNKER_ACCOUNT));
        assert_eq!(sdp_intents_bunker_text::WALLET_LOOKUP_DISCRIMINATOR, account_discriminator("WalletLookupV1"));
    }

    /// The lookup names the bunker and the vault's index, so the reader derives the vault.
    #[test]
    fn the_lookup_binds_its_version_bunker_index_and_reserved_bytes() {
        assert_eq!(WALLET_LOOKUP_SEED, b"wallet");
        let bunker = Address([3; 32]);
        let lookup = |index: u8| {
            [account_discriminator("WalletLookupV1").as_slice(), &[1], &bunker.0, &[index, 255], &[0; 5]].concat()
        };
        let mut data = lookup(2);
        assert_eq!(wallet_lookup_vault(&data), Some(BunkerAddresses::of(bunker, 2)));
        assert_ne!(wallet_lookup_vault(&lookup(0)), wallet_lookup_vault(&data));
        data[43] = 1;
        assert_eq!(wallet_lookup_vault(&data), None);
        data[43] = 0;
        data[8] = 2;
        assert_eq!(wallet_lookup_vault(&data), None);
    }

    /// The kind sits after the owner and the version, and a byte that names no kind reads as none.
    #[test]
    fn the_bunker_records_its_owners_kind_and_create_key() {
        let (owner, create_key) = (Address([3; 32]), Address([4; 32]));
        let header = super::super::BunkerHeaderV1::new(&owner, OwnerKind::Ed25519, &create_key);
        let mut data = header.account_data(&[]).unwrap();
        assert_eq!(bunker_owner(&data), Some(owner));
        assert_eq!(bunker_create_key(&data), Some(create_key));
        assert_eq!(bunker_maximum(&data), Some(super::super::MessageAge::DEFAULT));
        assert_eq!(bunker_owner_kind(&data), Some(OwnerKind::Ed25519));

        data[8 + 33] = 1;
        assert_eq!(bunker_owner_kind(&data), Some(OwnerKind::MlDsa44));
        data[8 + 33] = 2;
        assert_eq!(bunker_owner_kind(&data), None);
        assert_eq!(bunker_owner_kind(&data[..40]), None);
    }

    /// The open names the create key as a signer, the bunker that the create key derives, and the
    /// owner's key account, and ends with the owner's envelope and signature. Its budget covers the
    /// verification of its kind. The registration names the default vault.
    #[test]
    fn the_open_carries_the_create_key_the_owners_key_account_and_signature() {
        let (payer, owner, create_key) = (Address([2; 32]), Address([3; 32]), Address([5; 32]));
        let signature = [7; 2_420];
        let signed = TextSignature::of_text(sdp_intents_owner_schemes::OwnerSignature::new(1, &signature));
        let open = BunkerOpen { create_key, owner, signed: SignedOpen { kind: OwnerKind::MlDsa44, signature: signed } };
        let transaction = wallet_registration_transaction(payer, &WalletRegistration::Open(open)).unwrap();
        let (opening, register) = (&transaction.instructions[0], &transaction.instructions[1]);
        let addresses = BunkerAddresses::opened_by(&create_key).unwrap();

        let expected = [&instruction_discriminator("open")[..], &owner.0, &[1], &signed.tail().unwrap()].concat();
        assert_eq!(opening.data, expected);
        assert_eq!(opening.accounts[super::super::OPEN_CREATE_KEY], meta(create_key, AccountRole::ReadonlySigner));
        assert_eq!(opening.accounts[2].address, addresses.bunker);
        assert_eq!(opening.accounts[5].address, addresses.vault);
        assert_eq!(opening.accounts[8], meta(owner_key_address::<MlDsa44>(&owner).unwrap(), AccountRole::Writable));
        assert_eq!(register.data, [&instruction_discriminator("register_wallet")[..], &[0]].concat());
        assert_eq!(register.accounts[2].address, addresses.vault);
        assert_eq!(transaction.budget.compute_unit_limit, 500_000);

        let vault = BunkerAddresses::of(addresses.bunker, 3).unwrap();
        let registered = wallet_registration_transaction(payer, &WalletRegistration::Vault(vault)).unwrap();
        assert_eq!(registered.instructions.len(), 1);
        assert_eq!(registered.instructions[0].data[8..], [3]);
        assert_eq!(registered.budget.compute_unit_limit, 200_000);
    }

    /// An Ed25519 owner's open names the header-only key account at the Ed25519 seeds.
    #[test]
    fn an_ed25519_open_names_its_key_account() {
        let (owner, create_key) = (Address([3; 32]), Address([5; 32]));
        let signature = [7; 64];
        let signed = SignedOpen { kind: OwnerKind::Ed25519, signature: TextSignature::ed25519_text(&signature) };
        let open = WalletRegistration::Open(BunkerOpen { create_key, owner, signed });
        let instructions = wallet_registration(&Address([2; 32]), &open).unwrap();
        let key_account = super::super::key_account_address(OwnerKind::Ed25519, &owner).unwrap();

        assert_eq!(instructions[0].accounts[8], meta(key_account, AccountRole::Writable));
    }
}
