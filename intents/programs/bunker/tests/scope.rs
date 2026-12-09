//! A bunker's scope: the owner's signed text edits the entries, the mode only moves to a stricter
//! one, and the vault pays and gets back the rent of the entries. The registry's tests run intents
//! against a scope (`programs/registry/tests/registry/scope.rs`).

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id, InstructionData};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use sdp_intents_bunker_text::{
    bunker_account_len, bunker_cancel_text, bunker_scope_text, organization_name_hash, BunkerNonces, CancelScope,
    MessageAge, MessageWindow, ScopeEdit, ScopeEffect, ScopeMode, ScopeRent, ScopeRule, StoredScope,
};

mod owner_form;
mod support;

use owner_form::{ed25519, OwnerForm};
use support::REGISTRY;

const SOL: u64 = 1_000_000_000;

const WRONG_SIGNATURE: u32 = 6002;
const INVALID_WINDOW: u32 = 6003;
const SCOPE_LOCKED: u32 = 6008;
const BAD_SCOPE_NAME: u32 = 6009;
const SCOPE_NAME_TOO_LONG: u32 = 6010;
const SCOPE_ENTRY_CONFLICT: u32 = 6011;
const NO_SCOPE_CHANGE: u32 = 6012;

const TRANSFER: &str = "interface:chewing.glass/token.transfer@^1";
const SWAP: &str = "impl:chewing.glass/orca.whirlpools.swap@1.0.5";
const ORE: &str = "org:ore.com";

type Tested<T = ()> = Result<T, String>;

struct Bunker {
    svm: LiteSVM,
    relayer: Keypair,
    owner: Keypair,
}

/// A change that the owner signs: the names, the mode, and who signs.
struct Change<'a> {
    add: &'a [&'a str],
    remove: &'a [&'a str],
    mode: ScopeMode,
}

impl Change<'_> {
    const fn mode(mode: ScopeMode) -> Change<'static> {
        Change { add: &[], remove: &[], mode }
    }
}

impl Bunker {
    fn open() -> Tested<Self> {
        let mut svm = support::svm()?;
        let relayer = Keypair::new();
        svm.airdrop(&relayer.pubkey(), 10 * SOL).map_err(debug)?;
        let mut bunker = Self { svm, relayer, owner: Keypair::new() };
        bunker.svm.airdrop(&bunker.vault_address(), 5 * SOL).map_err(debug)?;

        let open = support::open(&bunker.relayer.pubkey(), &bunker.owner);
        bunker.send(open).map_err(debug)?;

        Ok(bunker)
    }

    fn bunker_address(&self) -> Address {
        support::bunker_of(&self.owner.pubkey())
    }

    fn vault_address(&self) -> Address {
        support::vault_of(&self.owner.pubkey())
    }

    fn send(&mut self, instruction: Instruction) -> Result<(), Option<u32>> {
        let budget = compute_budget(1_400_000);
        let blockhash = self.svm.latest_blockhash();
        let create_keys = support::create_keys(core::slice::from_ref(&instruction));
        let signers: Vec<&Keypair> = core::iter::once(&self.relayer).chain(&create_keys).collect();
        let message = Message::new_with_blockhash(&[budget, instruction], Some(&self.relayer.pubkey()), &blockhash);
        let transaction =
            VersionedTransaction::try_new(VersionedMessage::Legacy(message), &signers).map_err(|_| None)?;
        let sent = self.svm.send_transaction(transaction);
        self.svm.expire_blockhash();

        sent.map(drop).map_err(|failed| custom_code(&format!("{:?}", failed.err)))
    }

    fn data(&self) -> Tested<Vec<u8>> {
        Ok(self.svm.get_account(&self.bunker_address()).ok_or("no bunker")?.data)
    }

    fn nonces(&self) -> Tested<BunkerNonces> {
        let data = self.data()?;
        let epoch = *data.get(42..74).and_then(|bytes| bytes.first_chunk::<32>()).ok_or("no epoch")?;
        let (lanes, _) = data.get(74..330).ok_or("no lanes")?.as_chunks::<32>();

        Ok(BunkerNonces { epoch, lanes: <[[u8; 32]; 8]>::try_from(lanes).map_err(debug)? })
    }

    fn entries(&self) -> Tested<Vec<String>> {
        let data = self.data()?;
        let scope = StoredScope::parse(&data).ok_or("the scope does not parse")?;

        Ok(scope.entries.iter().map(|entry| entry.name().unwrap_or("?").to_owned()).collect())
    }

    fn mode(&self) -> Tested<ScopeMode> {
        let data = self.data()?;

        Ok(StoredScope::parse(&data).ok_or("the scope does not parse")?.mode)
    }

    /// The scope instruction of `change`, signed by `signer` over the text that the bunker renders.
    fn scope(&self, change: &Change<'_>, signer: &Keypair) -> Tested<Instruction> {
        self.scope_in(change, signer, OwnerForm::Raw)
    }

    fn scope_in(&self, change: &Change<'_>, signer: &Keypair, form: OwnerForm) -> Tested<Instruction> {
        let now = u64::try_from(self.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp).map_err(debug)?;
        let window = MessageWindow::new(now, now.saturating_add(60), now, MessageAge::DEFAULT).map_err(debug)?;
        let text = self.text(change, window)?;
        let signed = form.sign(signer, &text);
        let args = bunker::ScopeArgs {
            vault_index: 0,
            add: change.add.iter().map(|name| (*name).to_owned()).collect(),
            remove: change.remove.iter().map(|name| (*name).to_owned()).collect(),
            mode: change.mode.get(),
            issued_at: window.issued_at(),
            expires_at: window.expires_at(),
            envelope: signed.envelope,
            signature: ed25519(&signed.signature),
        };

        Ok(self.scope_instruction(args))
    }

    fn scope_instruction(&self, args: bunker::ScopeArgs<'_>) -> Instruction {
        let vault = self.vault_address();

        Instruction {
            program_id: bunker::ID,
            data: bunker::instruction::Scope { args }.data(),
            accounts: vec![
                AccountMeta::new(self.bunker_address(), false),
                AccountMeta::new(vault, false),
                AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
                support::no_owner_key(),
            ],
        }
    }

    /// The text that the bunker renders for `change`, as a client renders it.
    fn text(&self, change: &Change<'_>, window: MessageWindow) -> Tested<String> {
        let (add, remove) = (rules(change.add)?, rules(change.remove)?);
        let before = self.entries()?.len();
        let after = before.saturating_add(add.len()).saturating_sub(remove.len());
        let vault = sdp_intents_spec::Address(self.vault_address().to_bytes());
        let edit = ScopeEdit { add: &add, remove: &remove, mode: change.mode };
        let rent = ScopeRent::between(self.rent(before), self.rent(after));

        let effect = ScopeEffect { entries_after: after, rent };

        Ok(bunker_scope_text("mainnet", &vault, &edit, effect, &self.nonces()?.epoch_nonce(), window))
    }

    fn change(&mut self, change: &Change<'_>) -> Result<(), Option<u32>> {
        let instruction = self.scope(change, &self.owner).map_err(|_| None)?;

        self.send(instruction)
    }
}

#[test]
fn the_owner_adds_and_removes_entries_in_key_order() -> Tested {
    let mut bunker = Bunker::open()?;
    assert_eq!(bunker.mode()?, ScopeMode::Open);
    bunker.change(&Change { add: &[TRANSFER, SWAP, ORE], remove: &[], mode: ScopeMode::Scoped }).map_err(debug)?;
    assert_eq!(bunker.mode()?, ScopeMode::Scoped);

    let mut names = bunker.entries()?;
    let data = bunker.data()?;
    let keys: Vec<[u8; 32]> =
        StoredScope::parse(&data).ok_or("no scope")?.entries.iter().map(|entry| entry.key).collect();
    assert!(keys.windows(2).all(|pair| pair[0] < pair[1]), "the entries are not sorted by key");
    names.sort();
    assert_eq!(names, [SWAP, TRANSFER, ORE].map(str::to_owned));

    bunker.change(&Change { add: &[], remove: &[SWAP], mode: ScopeMode::Scoped }).map_err(debug)?;
    let mut names = bunker.entries()?;
    names.sort();
    assert_eq!(names, [TRANSFER, ORE].map(str::to_owned));

    Ok(())
}

/// Each stored key is the hash of its stored name, from the organization's registry account. A
/// caller never supplies a key.
/// The owner signs the scope text raw, or in an off-chain message that names the owner.
#[test]
fn a_scope_change_takes_the_text_raw_or_in_an_offchain_message() -> Tested {
    for form in OwnerForm::ALL {
        let mut bunker = Bunker::open()?;
        let change = Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Scoped };
        let instruction = bunker.scope_in(&change, &bunker.owner, form)?;

        assert_eq!(bunker.send(instruction).err(), form.refusal(), "{form:?}");
    }

    Ok(())
}

#[test]
fn every_stored_key_is_the_hash_of_its_name() -> Tested {
    let mut bunker = Bunker::open()?;
    bunker.change(&Change { add: &[TRANSFER, SWAP, ORE], remove: &[], mode: ScopeMode::Scoped }).map_err(debug)?;
    let data = bunker.data()?;

    for entry in StoredScope::parse(&data).ok_or("no scope")?.entries {
        let rule = ScopeRule::parse(entry.name().ok_or("a name is not UTF-8")?).map_err(debug)?;
        let organization = organization_name_hash(rule.organization());
        let publisher = Address::find_program_address(&[b"org", &organization], &REGISTRY).0;
        assert_eq!(entry.key, rule.key(&sdp_intents_spec::Address(publisher.to_bytes())));
        assert_eq!(entry.kind, rule.kind().get());
    }

    Ok(())
}

/// The signature covers the names. A relayer that swaps a signed name for another fails, so the
/// stored list is what the owner read.
#[test]
fn a_name_other_than_the_signed_one_is_refused() -> Tested {
    let mut bunker = Bunker::open()?;
    let instruction =
        bunker.scope(&Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Scoped }, &bunker.owner)?;
    let swapped = instruction.data.windows(TRANSFER.len()).position(|window| window == TRANSFER.as_bytes());
    let at = swapped.ok_or("the name is not in the data")?;
    let mut changed = instruction.clone();
    changed.data.splice(at..at + TRANSFER.len(), "interface:chewing.glass/token.transfer@^2".bytes());
    assert_eq!(bunker.send(changed), Err(Some(WRONG_SIGNATURE)));

    let other_key =
        bunker.scope(&Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Scoped }, &Keypair::new())?;
    assert_eq!(bunker.send(other_key), Err(Some(WRONG_SIGNATURE)));
    bunker.send(instruction).map_err(debug)?;

    Ok(())
}

#[test]
fn a_replayed_scope_text_is_refused() -> Tested {
    let mut bunker = Bunker::open()?;
    let add = bunker.scope(&Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Scoped }, &bunker.owner)?;
    bunker.send(add.clone()).map_err(debug)?;
    let remove = bunker.scope(&Change { add: &[], remove: &[TRANSFER], mode: ScopeMode::Scoped }, &bunker.owner)?;
    bunker.send(remove).map_err(debug)?;

    assert_eq!(bunker.send(add), Err(Some(WRONG_SIGNATURE)));
    assert!(bunker.entries()?.is_empty());

    Ok(())
}

#[test]
fn a_mode_never_moves_to_a_looser_one() -> Tested {
    for from in ScopeMode::ALL {
        for to in ScopeMode::ALL {
            let mut bunker = Bunker::open()?;
            bunker.change(&Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Open }).map_err(debug)?;
            if from != ScopeMode::Open {
                bunker.change(&Change::mode(from)).map_err(debug)?;
            }

            let sent = bunker.change(&Change { add: &[], remove: &[], mode: to });
            let expected = match (from.may_become(to), from == to) {
                (true, true) => Err(Some(NO_SCOPE_CHANGE)),
                (true, false) => Ok(()),
                (false, _) => Err(Some(SCOPE_LOCKED)),
            };
            assert_eq!(sent, expected, "{from:?} to {to:?}");
            let now = if sent.is_ok() { to } else { from };
            assert_eq!(bunker.mode()?, now, "{from:?} to {to:?}");
        }
    }

    Ok(())
}

#[test]
fn narrow_only_removes_and_never_adds() -> Tested {
    let mut bunker = Bunker::open()?;
    bunker.change(&Change { add: &[TRANSFER, SWAP], remove: &[], mode: ScopeMode::NarrowOnly }).map_err(debug)?;

    let add = Change { add: &[ORE], remove: &[], mode: ScopeMode::NarrowOnly };
    assert_eq!(bunker.change(&add), Err(Some(SCOPE_LOCKED)));
    let swap_one = Change { add: &[ORE], remove: &[SWAP], mode: ScopeMode::NarrowOnly };
    assert_eq!(bunker.change(&swap_one), Err(Some(SCOPE_LOCKED)));
    let add_and_freeze = Change { add: &[ORE], remove: &[], mode: ScopeMode::Frozen };
    assert_eq!(bunker.change(&add_and_freeze), Err(Some(SCOPE_LOCKED)));

    bunker.change(&Change { add: &[], remove: &[SWAP], mode: ScopeMode::NarrowOnly }).map_err(debug)?;
    assert_eq!(bunker.entries()?, [TRANSFER]);

    Ok(())
}

/// A frozen scope refuses every change. A cancel still moves the epoch.
#[test]
fn frozen_refuses_everything_but_cancel() -> Tested {
    let mut bunker = Bunker::open()?;
    bunker.change(&Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Frozen }).map_err(debug)?;

    for change in [
        Change { add: &[SWAP], remove: &[], mode: ScopeMode::Frozen },
        Change { add: &[], remove: &[TRANSFER], mode: ScopeMode::Frozen },
        Change::mode(ScopeMode::Frozen),
        Change::mode(ScopeMode::Open),
    ] {
        assert_eq!(bunker.change(&change), Err(Some(SCOPE_LOCKED)));
    }

    let before = bunker.nonces()?;
    let vault = sdp_intents_spec::Address(bunker.vault_address().to_bytes());
    let text = bunker_cancel_text("mainnet", &vault, &CancelScope::All(before.epoch_nonce()));
    let signature: [u8; 64] = bunker.owner.sign_message(text.as_bytes()).into();
    let args = bunker::CancelArgs { vault_index: 0, lane: None, envelope: Vec::new(), signature: ed25519(&signature) };
    let cancel = Instruction {
        program_id: bunker::ID,
        data: bunker::instruction::Cancel { args }.data(),
        accounts: vec![
            AccountMeta::new(bunker.bunker_address(), false),
            AccountMeta::new_readonly(bunker.vault_address(), false),
            support::no_owner_key(),
        ],
    };
    bunker.send(cancel).map_err(debug)?;
    assert_ne!(bunker.nonces()?.epoch, before.epoch);
    assert_eq!(bunker.entries()?, [TRANSFER]);

    Ok(())
}

#[test]
fn a_bad_name_or_a_conflict_is_refused() -> Tested {
    let mut bunker = Bunker::open()?;
    bunker.change(&Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Scoped }).map_err(debug)?;

    let mut bad = bunker.scope(&Change { add: &[SWAP], remove: &[], mode: ScopeMode::Scoped }, &bunker.owner)?;
    let at = bad.data.windows(SWAP.len()).position(|window| window == SWAP.as_bytes()).ok_or("no name")?;
    bad.data.splice(at..at + 4, "IMPL".bytes());
    assert_eq!(bunker.send(bad), Err(Some(BAD_SCOPE_NAME)));

    let long = format!("org:{}", "a".repeat(91));
    let too_long = bunker.scope_instruction(bunker::ScopeArgs {
        vault_index: 0,
        add: vec![long],
        remove: vec![],
        mode: ScopeMode::Scoped.get(),
        issued_at: 0,
        expires_at: 0,
        envelope: Vec::new(),
        signature: ed25519(&[0; 64]),
    });
    assert_eq!(bunker.send(too_long), Err(Some(SCOPE_NAME_TOO_LONG)));

    for conflict in [
        Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Scoped },
        Change { add: &[SWAP, SWAP], remove: &[], mode: ScopeMode::Scoped },
        Change { add: &[], remove: &[ORE], mode: ScopeMode::Scoped },
        Change { add: &[], remove: &[TRANSFER, TRANSFER], mode: ScopeMode::Scoped },
    ] {
        assert_eq!(bunker.change(&conflict), Err(Some(SCOPE_ENTRY_CONFLICT)));
    }

    assert_eq!(bunker.change(&Change::mode(ScopeMode::Scoped)), Err(Some(NO_SCOPE_CHANGE)));
    assert_eq!(bunker.entries()?, [TRANSFER]);

    Ok(())
}

#[test]
fn an_expired_scope_text_is_refused() -> Tested {
    let mut bunker = Bunker::open()?;
    let instruction =
        bunker.scope(&Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Scoped }, &bunker.owner)?;
    let mut clock = bunker.svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp += 61;
    bunker.svm.set_sysvar(&clock);

    assert_eq!(bunker.send(instruction), Err(Some(INVALID_WINDOW)));

    Ok(())
}

/// The vault pays the rent of each added entry and gets back the rent of each removed one, and the
/// account always holds exactly its rent-exempt balance. 500 entries take several texts.
#[test]
fn the_vault_pays_and_gets_back_the_rent_of_500_entries() -> Tested {
    let mut bunker = Bunker::open()?;
    let names: Vec<String> = (0..500).map(|index| format!("impl:chewing.glass/scope.test{index}@1.0.0")).collect();
    let vault = bunker.vault_address();

    for chunk in names.chunks(10) {
        let add: Vec<&str> = chunk.iter().map(String::as_str).collect();
        let before = bunker.svm.get_balance(&vault).ok_or("no vault")?;
        let entries = bunker.entries()?.len();
        bunker.change(&Change { add: &add, remove: &[], mode: ScopeMode::Scoped }).map_err(debug)?;

        let charged = before - bunker.svm.get_balance(&vault).ok_or("no vault")?;
        assert_eq!(charged, bunker.rent(entries + add.len()) - bunker.rent(entries));
        bunker.rent_exempt_exactly()?;
    }

    assert_eq!(bunker.entries()?.len(), 500);
    let before = bunker.svm.get_balance(&vault).ok_or("no vault")?;
    let removed: Vec<&str> = names.iter().take(20).map(String::as_str).collect();
    bunker.change(&Change { add: &[], remove: &removed, mode: ScopeMode::NarrowOnly }).map_err(debug)?;
    let refunded = bunker.svm.get_balance(&vault).ok_or("no vault")? - before;
    assert_eq!(refunded, bunker.rent(500) - bunker.rent(480));
    assert_eq!(bunker.entries()?.len(), 480);
    bunker.rent_exempt_exactly()
}

impl Bunker {
    /// The rent-exempt balance of a bunker with `entries` entries.
    fn rent(&self, entries: usize) -> u64 {
        self.svm.minimum_balance_for_rent_exemption(bunker_account_len(entries).unwrap_or(0))
    }

    fn rent_exempt_exactly(&self) -> Tested {
        let account = self.svm.get_account(&self.bunker_address()).ok_or("no bunker")?;
        assert_eq!(account.lamports, self.svm.minimum_balance_for_rent_exemption(account.data.len()));
        assert_eq!(Some(account.data.len()), bunker_account_len(self.entries()?.len()));

        Ok(())
    }
}

/// A vault without the lamports for the rent of a new entry keeps its scope.
#[test]
fn a_vault_that_cannot_pay_the_rent_changes_nothing() -> Tested {
    let mut bunker = Bunker::open()?;
    let vault = bunker.vault_address();
    let mut account = bunker.svm.get_account(&vault).ok_or("no vault")?;
    account.lamports = 1_000_000;
    bunker.svm.set_account(vault, account).map_err(debug)?;

    assert!(bunker.change(&Change { add: &[TRANSFER], remove: &[], mode: ScopeMode::Scoped }).is_err());
    assert!(bunker.entries()?.is_empty());
    assert_eq!(bunker.mode()?, ScopeMode::Open);

    Ok(())
}

fn rules<'a>(names: &[&'a str]) -> Tested<Vec<ScopeRule<'a>>> {
    names.iter().map(|name| ScopeRule::parse(name).map_err(debug)).collect()
}

fn compute_budget(units: u32) -> Instruction {
    let program = Address::from_str_const("ComputeBudget111111111111111111111111111111");

    Instruction { program_id: program, accounts: Vec::new(), data: [&[2u8][..], &units.to_le_bytes()].concat() }
}

fn custom_code(error: &str) -> Option<u32> {
    let (_, rest) = error.split_once("Custom(")?;
    let (code, _) = rest.split_once(')')?;

    code.parse().ok()
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
