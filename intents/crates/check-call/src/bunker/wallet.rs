use sdp_intents_message::WireMessage;
use sdp_intents_planner::{Budget, Transaction};
use sdp_intents_spec::Address;

use super::{open_instruction, verify_units, BunkerAccount, BunkerAddresses, BunkerOpen, OwnerKind, BUNKER_PROGRAM};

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

/// The program data that an open loads counts toward its loaded data. The bunker program holds
/// about 0.8 MB, and `open` also calls the registry, which holds about 1.2 MB.
const OPEN_LOADED_DATA: u32 = 4 * 1024 * 1024;

/// The transaction of `open`, paid by `payer`. The create key also signs it. The open creates the
/// wallet lookup of the default vault.
pub fn open_transaction(payer: Address, open: &BunkerOpen<'_>) -> Result<Transaction, String> {
    Ok(Transaction {
        fee_payer: payer,
        priority_fee_lamports: 0,
        budget: Budget {
            compute_unit_limit: verify_units(open.signed.kind).saturating_add(200_000),
            heap_size: 32 * 1024,
            loaded_accounts_data_size_limit: OPEN_LOADED_DATA,
        },
        instructions: vec![open_instruction(&payer, open)?],
    })
}

/// Whether `message` is the canonical transaction of `open` that `payer` pays: the bytes that
/// [`open_transaction`] compiles to at the message's blockhash and version. A relayer pays for a
/// lone open only in this form, so the open names no account and no signer beside its own.
pub fn is_canonical_open(message: &WireMessage, payer: Address, open: &BunkerOpen<'_>) -> Result<bool, String> {
    let expected = open_transaction(payer, open)?;
    let expected =
        WireMessage::compile(&expected, message.solana().recent_blockhash().to_bytes().into(), message.version(), &[])
            .map_err(|error| error.to_string())?;

    Ok(message.bytes() == expected.bytes())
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

    use sdp_intents_registry_client::instruction_discriminator;
    use sdp_intents_spec::AccountRole;

    use super::super::{meta, owner_key_address, MlDsa44, SignedOpen, TextSignature};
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

    /// The open names the create key as a signer, the bunker that the create key derives, the
    /// owner's key account and the default vault's lookup, and ends with the owner's envelope and
    /// signature. Its budget covers the verification of its kind.
    #[test]
    fn the_open_carries_the_create_key_the_owners_key_account_and_signature() {
        let (payer, owner, create_key) = (Address([2; 32]), Address([3; 32]), Address([5; 32]));
        let signature = [7; 2_420];
        let signed = TextSignature::of_text(sdp_intents_owner_schemes::OwnerSignature::new(1, &signature));
        let open = BunkerOpen { create_key, owner, signed: SignedOpen { kind: OwnerKind::MlDsa44, signature: signed } };
        let transaction = open_transaction(payer, &open).unwrap();
        let [opening] = transaction.instructions.as_slice() else { panic!("one open") };
        let addresses = BunkerAddresses::opened_by(&create_key).unwrap();
        let account = |at: usize| opening.accounts[at];

        let expected = [&instruction_discriminator("open")[..], &owner.0, &[1], &signed.tail().unwrap()].concat();
        assert_eq!(opening.data, expected);
        assert_eq!(account(super::super::OPEN_CREATE_KEY), meta(create_key, AccountRole::ReadonlySigner));
        assert_eq!(account(2).address, addresses.bunker);
        assert_eq!(account(5).address, addresses.vault);
        assert_eq!(account(8), meta(owner_key_address::<MlDsa44>(&owner).unwrap(), AccountRole::Writable));
        assert_eq!(account(9), meta(wallet_lookup_address(&addresses.vault).unwrap(), AccountRole::Writable));
        assert_eq!(opening.accounts.len(), 10);
        assert_eq!(transaction.budget.compute_unit_limit, 500_000);
    }

    /// An Ed25519 owner's open names the header-only key account at the Ed25519 seeds.
    #[test]
    fn an_ed25519_open_names_its_key_account() {
        let (owner, create_key) = (Address([3; 32]), Address([5; 32]));
        let signature = [7; 64];
        let signed = SignedOpen { kind: OwnerKind::Ed25519, signature: TextSignature::ed25519_text(&signature) };
        let transaction = open_transaction(Address([2; 32]), &BunkerOpen { create_key, owner, signed }).unwrap();
        let key_account = super::super::key_account_address(OwnerKind::Ed25519, &owner).unwrap();

        assert_eq!(transaction.instructions[0].accounts[8], meta(key_account, AccountRole::Writable));
        assert_eq!(transaction.budget.compute_unit_limit, 200_000);
    }
}
