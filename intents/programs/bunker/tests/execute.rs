//! Wallet settings and cancels require the owner's signature and move the bunker's nonces.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use sdp_intents_bunker_text::{bunker_cancel_text, BunkerNonces, CancelScope, Lane};

mod owner_form;
mod support;

use owner_form::{ed25519, OwnerForm};
use support::{discriminator, SLOT_HASHES};

const SOL: u64 = 1_000_000_000;

type Tested<T = ()> = Result<T, String>;

struct Bunker {
    svm: LiteSVM,
    relayer: Keypair,
    owner: Keypair,
}

impl Bunker {
    fn register_wallet(&mut self, vault: Address) -> Result<(), Option<u32>> {
        let lookup = Address::find_program_address(&[bunker::WALLET_LOOKUP_SEED, vault.as_ref()], &bunker::ID).0;
        let accounts = vec![
            AccountMeta::new(self.relayer.pubkey(), true),
            AccountMeta::new_readonly(self.bunker_address(), false),
            AccountMeta::new_readonly(vault, false),
            AccountMeta::new(lookup, false),
            AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
        ];

        let data = [&discriminator("register_wallet")[..], &[0]].concat();

        self.send(Instruction { program_id: bunker::ID, accounts, data })
    }

    fn open() -> Tested<Self> {
        Self::open_with(|_| Ok(()))
    }

    /// `prepare` runs on the chain before `open`, such as to set the SlotHashes sysvar.
    fn open_with(prepare: impl FnOnce(&mut LiteSVM) -> Tested) -> Tested<Self> {
        let mut svm = support::svm()?;
        prepare(&mut svm)?;
        let relayer = Keypair::new();
        svm.airdrop(&relayer.pubkey(), 10 * SOL).map_err(debug)?;
        let mut bunker = Self { svm, relayer, owner: Keypair::new() };

        let open = support::open(&bunker.relayer.pubkey(), &bunker.owner);
        bunker.send(open).map_err(|code| format!("{code:?}"))?;

        Ok(bunker)
    }

    fn bunker_address(&self) -> Address {
        support::bunker_of(&self.owner.pubkey())
    }

    fn vault_address(&self) -> Address {
        support::vault_of(&self.owner.pubkey())
    }

    fn send(&mut self, instruction: Instruction) -> Result<(), Option<u32>> {
        let blockhash = self.svm.latest_blockhash();
        let create_keys = support::create_keys(core::slice::from_ref(&instruction));
        let signers: Vec<&Keypair> = core::iter::once(&self.relayer).chain(&create_keys).collect();
        let message = Message::new_with_blockhash(&[instruction], Some(&self.relayer.pubkey()), &blockhash);
        let transaction =
            VersionedTransaction::try_new(VersionedMessage::Legacy(message), &signers).map_err(|_| None)?;
        let sent = self.svm.send_transaction(transaction);
        self.svm.expire_blockhash();

        sent.map(drop).map_err(|failed| custom_code(&format!("{:?}", failed.err)))
    }
}

#[test]
fn the_lookup_records_the_bunker_of_the_canonical_vault() -> Tested {
    let mut bunker = Bunker::open()?;
    let wrong_vault = Address::new_unique();
    assert!(bunker.register_wallet(wrong_vault).is_err());
    let vault = bunker.vault_address();
    bunker.register_wallet(vault).map_err(debug)?;
    let lookup = Address::find_program_address(&[bunker::WALLET_LOOKUP_SEED, vault.as_ref()], &bunker::ID).0;
    let account = bunker.svm.get_account(&lookup).ok_or("the lookup is absent")?;
    assert_eq!(account.owner, bunker::ID);
    assert_eq!(account.data.len(), 48);
    assert_eq!(account.data.get(8), Some(&1));
    assert_eq!(account.data.get(9..41), Some(bunker.bunker_address().as_ref()));
    assert_eq!(account.data.get(41), Some(&0));
    assert_eq!(account.data.get(43..), Some([0; 5].as_slice()));
    assert!(bunker.register_wallet(vault).is_err());

    Ok(())
}

/// The epoch and the lanes follow the discriminator, the owner, the version and the owner's kind.
const EPOCH: core::ops::Range<usize> = 42..74;
const LANES: core::ops::Range<usize> = 74..330;

impl Bunker {
    fn nonces(&self) -> Tested<BunkerNonces> {
        let account = self.svm.get_account(&self.bunker_address()).ok_or("no bunker")?;
        let epoch = *account.data.get(EPOCH).and_then(|bytes| bytes.first_chunk::<32>()).ok_or("no epoch")?;
        let lanes = account.data.get(LANES).ok_or("no lanes")?;
        let (chunks, _) = lanes.as_chunks::<32>();
        let lanes = <[[u8; 32]; 8]>::try_from(chunks).map_err(debug)?;

        Ok(BunkerNonces { epoch, lanes })
    }

    fn cancel(&self, lane: Option<u8>, signer: &Keypair) -> Tested<Instruction> {
        self.cancel_in(lane, signer, OwnerForm::Raw)
    }

    fn cancel_in(&self, lane: Option<u8>, signer: &Keypair, form: OwnerForm) -> Tested<Instruction> {
        use anchor_lang::InstructionData;
        let nonces = self.nonces()?;
        let scope = match lane {
            None => CancelScope::All(nonces.epoch_nonce()),
            Some(lane) => CancelScope::Lane(nonces.lane_nonce(Lane::try_from(lane).map_err(debug)?)),
        };
        let vault = self.vault_address();
        let text = bunker_cancel_text("mainnet", &sdp_intents_spec::Address(vault.to_bytes()), &scope);
        let signed = form.sign(signer, &text);
        let args = bunker::CancelArgs {
            vault_index: 0,
            lane,
            envelope: signed.envelope,
            signature: ed25519(&signed.signature),
        };

        Ok(Instruction {
            program_id: bunker::ID,
            data: bunker::instruction::Cancel { args }.data(),
            accounts: vec![
                AccountMeta::new(self.bunker_address(), false),
                AccountMeta::new_readonly(vault, false),
                support::no_owner_key(),
            ],
        })
    }
}

#[test]
fn a_cancel_of_every_text_moves_every_lane_and_cannot_replay() -> Tested {
    let mut bunker = Bunker::open()?;
    let lanes =
        |nonces: &BunkerNonces| (0..8).map(|lane| nonces.lane_nonce(Lane::try_from(lane).unwrap())).collect::<Vec<_>>();
    let before = lanes(&bunker.nonces()?);
    let instruction = bunker.cancel(None, &bunker.owner)?;
    bunker.send(instruction.clone()).map_err(debug)?;

    let after = lanes(&bunker.nonces()?);
    assert!(before.iter().zip(&after).all(|(old, new)| old != new));
    assert_eq!(bunker.send(instruction), Err(Some(6002)));

    Ok(())
}

#[test]
fn a_lane_cancel_moves_only_that_lane() -> Tested {
    let mut bunker = Bunker::open()?;
    let before = bunker.nonces()?;
    bunker.send(bunker.cancel(Some(3), &bunker.owner)?).map_err(debug)?;

    let after = bunker.nonces()?;
    assert_eq!(after.epoch, before.epoch);
    assert_ne!(after.lanes[3], before.lanes[3]);
    assert!((0..8).filter(|lane| *lane != 3).all(|lane| after.lanes[lane] == before.lanes[lane]));
    let mut past_the_lanes = bunker.cancel(Some(3), &bunker.owner)?;
    let lane_byte = past_the_lanes.data.get_mut(10).ok_or("no lane")?;
    *lane_byte = 8;
    assert_eq!(bunker.send(past_the_lanes), Err(Some(6005)));

    Ok(())
}

/// The owner signs the cancel text raw, or in an off-chain message that names the owner.
#[test]
fn a_cancel_takes_the_text_raw_or_in_an_offchain_message() -> Tested {
    for form in OwnerForm::ALL {
        let mut bunker = Bunker::open()?;
        let instruction = bunker.cancel_in(None, &bunker.owner, form)?;

        assert_eq!(bunker.send(instruction).err(), form.refusal(), "{form:?}");
    }

    Ok(())
}

#[test]
fn only_the_owner_can_cancel() -> Tested {
    let mut bunker = Bunker::open()?;

    assert_eq!(bunker.send(bunker.cancel(None, &Keypair::new())?), Err(Some(6002)));

    Ok(())
}

/// The bunker verifies with the scheme of the owner kind that it records. A signature that names
/// another kind fails.
#[test]
fn a_signature_of_another_kind_is_refused() -> Tested {
    let mut bunker = Bunker::open()?;
    let mut other_kind = bunker.cancel(None, &bunker.owner)?;
    let kind = other_kind.data.get_mut(14).ok_or("no kind")?;
    *kind = 1;

    assert_eq!(bunker.send(other_kind), Err(Some(6014)));

    Ok(())
}

/// The order of the Ed25519 group, little-endian.
const GROUP_ORDER: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
];

/// A signature's S plus the group order verifies loosely as the same signature. The bunker
/// verifies strictly, so a relayer cannot send a second signature and fork the lane chain.
#[test]
fn a_malleated_signature_is_refused() -> Tested {
    let mut bunker = Bunker::open()?;
    let signed = bunker.cancel(None, &bunker.owner)?;
    let mut malleated = signed.clone();
    let s = malleated.data.get_mut(51..83).ok_or("no signature")?;
    let carry = s.iter_mut().zip(GROUP_ORDER).fold(0u16, |carry, (byte, order)| {
        let sum = u16::from(*byte) + u16::from(order) + carry;
        *byte = sum.to_le_bytes()[0];
        sum >> 8
    });
    assert_eq!(carry, 0);

    assert_eq!(bunker.send(malleated), Err(Some(6002)));
    bunker.send(signed).map_err(debug)?;

    Ok(())
}

/// `open` seeds the epoch with the newest slot hash, so the same bunker on another chain or a
/// local fork starts at other nonces, and a text signed there does not run here.
#[test]
fn open_seeds_the_epoch_with_the_newest_slot_hash() -> Tested {
    let newest = [7; 32];
    let slot_hashes = [&1u64.to_le_bytes()[..], &42u64.to_le_bytes(), &newest].concat();
    let bunker = Bunker::open_with(|svm| {
        let account = solana_account::Account {
            lamports: svm.minimum_balance_for_rent_exemption(slot_hashes.len()),
            data: slot_hashes,
            owner: Address::from_str_const("Sysvar1111111111111111111111111111111111111"),
            executable: false,
            rent_epoch: 0,
        };
        svm.set_account(SLOT_HASHES, account).map_err(debug)
    })?;

    let address = sdp_intents_spec::Address(bunker.bunker_address().to_bytes());
    assert_eq!(bunker.nonces()?, BunkerNonces::opened(&address, &newest));
    assert_ne!(bunker.nonces()?, BunkerNonces::opened(&address, &[8; 32]));

    Ok(())
}

fn custom_code(error: &str) -> Option<u32> {
    let (_, rest) = error.split_once("Custom(")?;
    let (code, _) = rest.split_once(')')?;

    code.parse().ok()
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

impl Bunker {
    fn configuration(&self, maximum: u32, signer: &Keypair) -> Tested<Instruction> {
        self.configuration_in(maximum, signer, OwnerForm::Raw)
    }

    fn configuration_in(&self, maximum: u32, signer: &Keypair, form: OwnerForm) -> Tested<Instruction> {
        use anchor_lang::InstructionData;
        use sdp_intents_bunker_text::{bunker_settings_text, MessageAge, MessageWindow};
        let clock = self.svm.get_sysvar::<solana_clock::Clock>();
        let now = u64::try_from(clock.unix_timestamp).map_err(debug)?;
        let nonce = self.nonces()?.epoch_nonce();
        let window = MessageWindow::new(now, now.checked_add(60).ok_or("time overflow")?, now, MessageAge::DEFAULT)
            .map_err(debug)?;
        let vault = self.vault_address();
        let maximum_age = MessageAge::try_from(maximum).map_err(debug)?;
        let text =
            bunker_settings_text("mainnet", &sdp_intents_spec::Address(vault.to_bytes()), &nonce, maximum_age, window);
        let signed = form.sign(signer, &text);
        let args = bunker::ConfigureArgs {
            vault_index: 0,
            max_message_age_seconds: maximum,
            issued_at: now,
            expires_at: window.expires_at(),
            envelope: signed.envelope,
            signature: ed25519(&signed.signature),
        };

        Ok(Instruction {
            program_id: bunker::ID,
            data: bunker::instruction::Configure { args }.data(),
            accounts: vec![
                AccountMeta::new(self.bunker_address(), false),
                AccountMeta::new_readonly(vault, false),
                support::no_owner_key(),
            ],
        })
    }
}

/// The owner signs the settings text raw, or in an off-chain message that names the owner.
#[test]
fn a_configuration_takes_the_text_raw_or_in_an_offchain_message() -> Tested {
    for form in OwnerForm::ALL {
        let mut bunker = Bunker::open()?;
        let instruction = bunker.configuration_in(86400, &bunker.owner, form)?;

        assert_eq!(bunker.send(instruction).err(), form.refusal(), "{form:?}");
    }

    Ok(())
}

#[test]
fn only_the_owner_can_change_the_lifetime() -> Tested {
    let mut bunker = Bunker::open()?;
    let instruction = bunker.configuration(86400, &Keypair::new())?;
    assert_eq!(bunker.send(instruction), Err(Some(6002)));

    Ok(())
}

#[test]
fn the_signature_binds_the_new_lifetime() -> Tested {
    let mut bunker = Bunker::open()?;
    let mut instruction = bunker.configuration(86400, &bunker.owner)?;
    instruction.data.get_mut(9..13).ok_or("no lifetime")?.copy_from_slice(&300u32.to_le_bytes());
    assert_eq!(bunker.send(instruction), Err(Some(6002)));

    Ok(())
}

/// A maximum under two minutes would refuse every text that starts early, and the settings change
/// that raises it. The bunker refuses it before it checks the signature.
#[test]
fn a_lifetime_under_the_floor_is_refused() -> Tested {
    let mut bunker = Bunker::open()?;
    let mut instruction = bunker.configuration(86400, &bunker.owner)?;
    instruction.data.get_mut(9..13).ok_or("no lifetime")?.copy_from_slice(&60u32.to_le_bytes());
    assert_eq!(bunker.send(instruction), Err(Some(6003)));

    Ok(())
}

/// The bunker holds the lifetime, so a vault without a wallet lookup configures it.
#[test]
fn a_configuration_updates_the_bunker_and_cannot_replay() -> Tested {
    let mut bunker = Bunker::open()?;
    let instruction = bunker.configuration(86400, &bunker.owner)?;
    bunker.send(instruction.clone()).map_err(debug)?;
    let account = bunker.svm.get_account(&bunker.bunker_address()).ok_or("no bunker")?;
    let stored = sdp_intents_bunker_text::BunkerAccount::parse(&account.data).map_err(debug)?;
    assert_eq!(stored.maximum().seconds(), 86400);
    let lookup =
        Address::find_program_address(&[bunker::WALLET_LOOKUP_SEED, bunker.vault_address().as_ref()], &bunker::ID).0;
    assert!(bunker.svm.get_account(&lookup).is_none_or(|account| account.data.is_empty()));
    assert_eq!(bunker.send(instruction), Err(Some(6002)));

    Ok(())
}

impl Bunker {
    /// A cancel of every text, sent with the vault at `index`, over the text that names `signed_for`.
    fn cancel_from(&self, index: u8, signed_for: &Address) -> Tested<Instruction> {
        use anchor_lang::InstructionData;
        let scope = CancelScope::All(self.nonces()?.epoch_nonce());
        let text = bunker_cancel_text("mainnet", &sdp_intents_spec::Address(signed_for.to_bytes()), &scope);
        let signature: [u8; 64] = self.owner.sign_message(text.as_bytes()).into();
        let args =
            bunker::CancelArgs { vault_index: index, lane: None, envelope: Vec::new(), signature: ed25519(&signature) };
        let vault = support::vault_at(&self.bunker_address(), index);

        Ok(Instruction {
            program_id: bunker::ID,
            data: bunker::instruction::Cancel { args }.data(),
            accounts: vec![
                AccountMeta::new(self.bunker_address(), false),
                AccountMeta::new_readonly(vault, false),
                support::no_owner_key(),
            ],
        })
    }
}

/// A text names the address of one vault, so a text signed for vault 0 does not run from vault 1.
/// The vault account must be the one that the index derives.
#[test]
fn a_text_signed_for_vault_0_is_refused_from_vault_1() -> Tested {
    let mut bunker = Bunker::open()?;
    let vault_1 = support::vault_at(&bunker.bunker_address(), 1);

    assert_eq!(bunker.send(bunker.cancel_from(1, &bunker.vault_address())?), Err(Some(6002)));
    let mut wrong_vault = bunker.cancel_from(1, &vault_1)?;
    wrong_vault.accounts.get_mut(1).ok_or("no vault")?.pubkey = bunker.vault_address();
    assert!(bunker.send(wrong_vault).is_err());
    bunker.send(bunker.cancel_from(1, &vault_1)?).map_err(debug)?;

    Ok(())
}
