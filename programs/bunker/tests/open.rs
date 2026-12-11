//! `open` labels vault 0 `Vault 0` in the vault's own book, through the registry. Each book that
//! the owner can make still lets a later open succeed, and only the missing entry is written.

use anchor_lang::solana_program::instruction::AccountMeta;
use anchor_lang::solana_program::instruction::Instruction;
use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use bunker::{OpenArgs, OwnerSignatureArgs, OWNER_ED25519};
use sdp_intents_bunker_text::offchain::{v1_wire, SignedForm};
use sdp_intents_bunker_text::{owned_bunkers, owner_key_len, BunkerAccount, ScopeMode, StoredScope};
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::labels::{
    KindV1, LabelV1, Labels, LabelsHeaderV1, LABELS_DISCRIMINATOR, MAX_KINDS, OWN_BOOK_NAME_HASH,
};
use sdp_intents_spec::wire::PodU32;

mod support;

use support::{book, REGISTRY};

const SOL: u64 = 1_000_000_000;
const VAULT_0: &str = "Vault 0";
const WRONG_SIGNATURE: u32 = 6002;

type Tested<T = ()> = Result<T, String>;

struct Opening {
    svm: LiteSVM,
    payer: Keypair,
    owner: Keypair,
}

impl Opening {
    fn new() -> Tested<Self> {
        let mut svm = support::svm()?;
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10 * SOL).map_err(debug)?;

        Ok(Self { svm, payer, owner: Keypair::new() })
    }

    fn vault(&self) -> Address {
        support::vault_of(&self.owner.pubkey())
    }

    fn owner_key(&self) -> AccountMeta {
        AccountMeta::new(support::owner_key(OWNER_ED25519, &self.owner.pubkey()), false)
    }

    fn open(&mut self) -> Tested {
        self.send(support::open(&self.payer.pubkey(), &self.owner))
    }

    /// `open` with the owner's Ed25519 `signature` in the form that `envelope` heads.
    fn signed_open(&self, signature: &[u8], envelope: Vec<u8>) -> Instruction {
        let args = OpenArgs {
            owner: self.owner.pubkey(),
            kind: OWNER_ED25519,
            envelope,
            signature: OwnerSignatureArgs { kind: OWNER_ED25519, bytes: signature },
        };

        support::open_with(&self.payer.pubkey(), args, self.owner_key())
    }

    fn send(&mut self, instruction: Instruction) -> Tested {
        let create_keys = support::create_keys(core::slice::from_ref(&instruction));

        self.send_signed(instruction, &create_keys.iter().collect::<Vec<_>>())
    }

    /// Sends `instruction` signed by the payer and `signers`.
    fn send_signed(&mut self, instruction: Instruction, signers: &[&Keypair]) -> Tested {
        let blockhash = self.svm.latest_blockhash();
        let message = Message::new_with_blockhash(&[instruction], Some(&self.payer.pubkey()), &blockhash);
        let signers: Vec<&Keypair> = core::iter::once(&self.payer).chain(signers.iter().copied()).collect();
        let transaction = VersionedTransaction::try_new(VersionedMessage::Legacy(message), &signers).map_err(debug)?;
        self.svm.send_transaction(transaction).map_err(|failed| format!("{:?}", failed.err))?;
        self.svm.expire_blockhash();

        Ok(())
    }

    fn book_data(&self) -> Tested<Vec<u8>> {
        Ok(self.svm.get_account(&book(&self.owner.pubkey())).ok_or("no book")?.data)
    }

    /// The labels of the book, by address.
    fn entries(&self) -> Tested<Vec<(Address, String)>> {
        let data = self.book_data()?;
        let labels = Labels::parse(&data).map_err(debug)?;

        labels
            .entries
            .iter()
            .map(|entry| Ok((Address::new_from_array(entry.address.0), entry.label().map_err(debug)?.to_owned())))
            .collect()
    }

    /// Writes the vault's book as the registry would, because the vault is a PDA that cannot sign
    /// `add_labels` here.
    fn write_book(&mut self, kinds: &[&str], entries: &[(Address, &str)]) -> Tested {
        let owner = sdp_intents_spec::Address(self.vault().to_bytes());
        let header = LabelsHeaderV1 {
            authority: owner,
            owner,
            name_hash: OWN_BOOK_NAME_HASH,
            kind_count: u8::try_from(kinds.len()).map_err(debug)?,
            count: PodU32::new(u32::try_from(entries.len()).map_err(debug)?),
        };
        let kinds = kinds.iter().map(|kind| KindV1::new(kind).map_err(debug)).collect::<Tested<Vec<_>>>()?;
        let entries = entries
            .iter()
            .map(|(address, label)| LabelV1::new(&owner, spec(address), 0, label).map_err(debug))
            .collect::<Tested<Vec<_>>>()?;
        let data = [
            &LABELS_DISCRIMINATOR[..],
            bytemuck::bytes_of(&header),
            bytemuck::cast_slice(&kinds),
            bytemuck::cast_slice(&entries),
        ]
        .concat();

        self.set_book(data, REGISTRY)
    }

    fn set_book(&mut self, data: Vec<u8>, owner: Address) -> Tested {
        let account = solana_account::Account {
            lamports: self.svm.minimum_balance_for_rent_exemption(data.len()),
            data,
            owner,
            executable: false,
            rent_epoch: 0,
        };

        self.svm.set_account(book(&self.owner.pubkey()), account).map_err(debug)
    }
}

#[test]
fn open_creates_the_book_with_the_vault_as_my_vault() -> Tested {
    let mut opening = Opening::new()?;
    opening.open()?;

    let data = opening.book_data()?;
    let labels = Labels::parse(&data).map_err(debug)?;
    assert_eq!(labels.header.owner.0, opening.vault().to_bytes());
    assert_eq!(labels.header.authority.0, opening.vault().to_bytes());
    assert_eq!(labels.header.name_hash, OWN_BOOK_NAME_HASH);
    assert_eq!(opening.entries()?, [(opening.vault(), VAULT_0.to_owned())]);
    let entry = labels.entries.first().ok_or("no entry")?;
    assert_eq!(labels.kind(entry), Ok("wallet"));
    assert_eq!(opening.svm.get_account(&book(&opening.owner.pubkey())).ok_or("no book")?.owner, REGISTRY);

    Ok(())
}

#[test]
fn open_sets_the_default_organization_scope() -> Tested {
    let mut opening = Opening::new()?;
    opening.open()?;

    let address = support::bunker_of(&opening.owner.pubkey());
    let account = opening.svm.get_account(&address).ok_or("no bunker")?;
    let scope = StoredScope::parse(&account.data).ok_or("no scope")?;

    assert_eq!(scope.mode, ScopeMode::Scoped);
    let mut entries = scope.entries.iter().filter_map(|entry| entry.name()).collect::<Vec<_>>();
    entries.sort_unstable();
    let expected: &[&str] = if cfg!(feature = "devnet") {
        &["org:bunker", "org:chewing.glass", "org:solana.org"]
    } else {
        &["org:bunker", "org:solana.org"]
    };

    assert_eq!(entries, expected);
    assert_eq!(Some(account.data.len()), sdp_intents_bunker_text::opened_bunker_len(bunker::CLUSTER));
    assert!(scope.entries.windows(2).all(|pair| matches!(pair, [left, right] if left.key < right.key)));

    Ok(())
}

#[test]
fn open_adds_the_entry_to_an_existing_book() -> Tested {
    let mut opening = Opening::new()?;
    let usdc = Address::new_unique();
    opening.write_book(&["mint"], &[(usdc, "USDC")])?;
    opening.open()?;

    assert_eq!(opening.entries()?, [(usdc, "USDC".to_owned()), (opening.vault(), VAULT_0.to_owned())]);

    Ok(())
}

/// A bunker whose accounts are gone opens again. Its book already holds the entry, so the book does
/// not change.
#[test]
fn a_reopen_leaves_the_book_as_it_is() -> Tested {
    let mut opening = Opening::new()?;
    opening.open()?;
    let before = opening.book_data()?;

    let gone = [support::bunker_of(&opening.owner.pubkey()), support::lookup_of(&opening.vault())];
    for address in gone {
        opening.svm.set_account(address, solana_account::Account::default()).map_err(debug)?;
    }

    opening.open()?;

    assert_eq!(opening.book_data()?, before);

    Ok(())
}

/// The owner can name the vault otherwise, fill every kind, or hold `Vault 0` for another address
/// in a book from before the rule. Open still succeeds, and the book stays as the owner left it.
#[test]
fn open_succeeds_on_every_book_that_the_owner_can_make() -> Tested {
    let other = Address::new_unique();
    let every_kind: Vec<String> = (0..MAX_KINDS).map(|kind| format!("kind{kind}")).collect();
    let every_kind: Vec<&str> = every_kind.iter().map(String::as_str).collect();

    for vault_label in [Some("savings"), Some("My Vault"), None] {
        let mut opening = Opening::new()?;
        match vault_label {
            Some(label) => opening.write_book(&["wallet"], &[(opening.vault(), label)])?,
            None => opening.write_book(&every_kind, &[])?,
        }

        let before = opening.book_data()?;
        opening.open()?;
        assert_eq!(opening.book_data()?, before);
    }

    let mut opening = Opening::new()?;
    let mut data = Vec::new();
    {
        let owner = sdp_intents_spec::Address(opening.vault().to_bytes());
        let header = LabelsHeaderV1 {
            authority: owner,
            owner,
            name_hash: OWN_BOOK_NAME_HASH,
            kind_count: 1,
            count: PodU32::new(1),
        };
        let label_len = u8::try_from(VAULT_0.len()).map_err(debug)?;
        let entry = LabelV1 { address: spec(&other), kind: 0, label_len, label: label_bytes(VAULT_0) };
        let kind = KindV1::new("wallet").map_err(debug)?;
        data.extend([&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), bytemuck::bytes_of(&kind)].concat());
        data.extend_from_slice(bytemuck::bytes_of(&entry));
    }
    opening.set_book(data.clone(), REGISTRY)?;
    opening.open()?;
    assert_eq!(opening.book_data()?, data);

    Ok(())
}

/// Lamports at the book's address before it exists do not stop the open.
#[test]
fn open_creates_a_book_whose_address_holds_lamports() -> Tested {
    let mut opening = Opening::new()?;
    opening.svm.airdrop(&book(&opening.owner.pubkey()), SOL).map_err(|failed| format!("{:?}", failed.err))?;
    opening.open()?;

    assert_eq!(opening.entries()?, [(opening.vault(), VAULT_0.to_owned())]);

    Ok(())
}

fn spec(address: &Address) -> sdp_intents_spec::Address {
    sdp_intents_spec::Address(address.to_bytes())
}

fn label_bytes(label: &str) -> [u8; 30] {
    let mut bytes = [0; 30];
    bytes.iter_mut().zip(label.bytes()).for_each(|(slot, byte)| *slot = byte);

    bytes
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Only the owner's signature of its own open text opens its bunker. A signature of another key,
/// of another bunker's open text, or of another network's open text fails.
#[test]
fn an_open_needs_the_owners_signature_of_its_open_text() -> Tested {
    let mut opening = Opening::new()?;
    let owner = opening.owner.pubkey();
    let other = Keypair::new();
    let signatures = [
        other.sign_message(support::open_text(&owner).as_bytes()),
        opening.owner.sign_message(support::open_text(&other.pubkey()).as_bytes()),
        opening.owner.sign_message(support::open_text_on("devnet", &owner).as_bytes()),
    ];

    for signature in signatures {
        let refused = opening.send(opening.signed_open(signature.as_ref(), Vec::new())).err().unwrap_or_default();
        assert!(refused.contains(&format!("Custom({WRONG_SIGNATURE})")), "{refused}");
    }

    opening.open()?;
    assert_eq!(opening.entries()?, [(opening.vault(), VAULT_0.to_owned())]);

    Ok(())
}

/// An open lists the bunker under the key that its args name only with that key's signature of the
/// open text. An attacker who signs the victim's open text with its own key fails, and the victim's
/// key account is not created.
#[test]
fn listing_a_bunker_under_a_key_that_did_not_sign_fails_at_open() -> Tested {
    let mut opening = Opening::new()?;
    let victim = opening.owner.pubkey();
    let attacker = Keypair::new();
    let signature = attacker.sign_message(support::open_text(&victim).as_bytes());

    let refused = opening.send(opening.signed_open(signature.as_ref(), Vec::new())).err().unwrap_or_default();
    assert!(refused.contains(&format!("Custom({WRONG_SIGNATURE})")), "{refused}");
    assert!(opening.svm.get_account(&support::owner_key(OWNER_ED25519, &victim)).is_none());
    assert!(opening.svm.get_account(&support::bunker_of(&victim)).is_none());

    Ok(())
}

/// An Ed25519 owner can sign the open text in an off-chain message, as a Ledger does.
#[test]
fn an_ed25519_owner_opens_with_an_offchain_message() -> Tested {
    let mut opening = Opening::new()?;
    let owner = opening.owner.pubkey().to_bytes();
    let envelope = v1_wire(&[owner]);
    let form = SignedForm::parse(&envelope).map_err(debug)?;
    let text = support::open_text(&opening.owner.pubkey());
    let content = [text.as_bytes()];
    let message = form.preamble(&owner, &content).map_err(debug)?.message(&content);
    let signature = opening.owner.sign_message(&message);

    opening.send(opening.signed_open(signature.as_ref(), envelope))?;
    assert_eq!(opening.entries()?, [(opening.vault(), VAULT_0.to_owned())]);

    Ok(())
}

/// One owner key opens two bunkers, each at the address of its own create key. Each bunker records
/// its create key, and the owner's key account lists both bunkers in the order that they opened.
#[test]
fn one_owner_opens_two_bunkers() -> Tested {
    let mut opening = Opening::new()?;
    let owner = opening.owner.pubkey();
    let second_key = Keypair::new();
    opening.open()?;
    let second = support::open_at(&opening.payer.pubkey(), &second_key.pubkey(), &opening.owner);
    opening.send_signed(second, &[&second_key])?;

    let first_bunker = support::bunker_of(&owner);
    let second_bunker = support::bunker_at(&second_key.pubkey());
    let create_keys = [support::create_key(&owner).pubkey(), second_key.pubkey()];
    for (bunker, create_key) in [first_bunker, second_bunker].iter().zip(create_keys) {
        let data = opening.svm.get_account(bunker).ok_or("no bunker")?.data;
        let account = BunkerAccount::parse(&data).map_err(debug)?;
        assert_eq!(account.owner().0, owner.to_bytes());
        assert_eq!(account.create_key().0, create_key.to_bytes());
    }

    let key_account = opening.svm.get_account(&support::owner_key(OWNER_ED25519, &owner)).ok_or("no key account")?;
    assert_eq!(key_account.owner, bunker::ID);
    let listed = owned_bunkers(&key_account.data, OwnerKind::Ed25519).map_err(debug)?;
    assert_eq!(listed, [spec(&first_bunker), spec(&second_bunker)]);
    assert_eq!(key_account.data.len(), owner_key_len(OwnerKind::Ed25519, 2).ok_or("no length")?);
    assert_eq!(key_account.lamports, opening.svm.minimum_balance_for_rent_exemption(key_account.data.len()));
    let second_vault = support::vault_at(&second_bunker, 0);
    assert_ne!(second_vault, opening.vault());
    let second_book = opening.svm.get_account(&support::book_at(&second_vault)).ok_or("no second book")?;
    let labels = Labels::parse(&second_book.data).map_err(debug)?;
    assert_eq!(labels.header.owner, spec(&second_vault));

    Ok(())
}

/// The create key must sign, so no one opens a bunker at the address of another's create key.
#[test]
fn an_open_needs_the_create_key_to_sign() -> Tested {
    let mut opening = Opening::new()?;
    let mut unsigned = support::open(&opening.payer.pubkey(), &opening.owner);
    unsigned.accounts.get_mut(1).ok_or("no create key")?.is_signer = false;

    let refused = opening.send_signed(unsigned, &[]).err().unwrap_or_default();
    assert!(refused.contains("MissingRequiredSignature") || refused.contains("Custom("), "{refused}");
    assert!(opening.svm.get_account(&support::bunker_of(&opening.owner.pubkey())).is_none());

    let other_key = Keypair::new();
    let mut elsewhere = support::open(&opening.payer.pubkey(), &opening.owner);
    elsewhere.accounts.get_mut(1).ok_or("no create key")?.pubkey = other_key.pubkey();
    assert!(opening.send_signed(elsewhere, &[&other_key]).is_err());

    opening.open()?;

    Ok(())
}
