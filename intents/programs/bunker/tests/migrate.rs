//! `migrate_bunker`, `migrate_vault_tokens` and `close_migrated_bunker` against bunker, lookup and
//! key accounts that devnet held at slot 531267021 on 2026-12-09. Devnet held no bunker with scope
//! entries and no vault token account in a fixture, so some cases add entries or token accounts.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id, InstructionData};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use bunker::{MigrateBunkerArgs, OWNER_ED25519, OWNER_ML_DSA_44};
use sdp_intents_bunker_text::{
    organization_name_hash, owned_bunkers, BunkerAccount, LegacyScopeMode, ScopeEntry, ScopeMode, ScopeRule,
    WalletLookup, ADMIN_ORGANIZATION,
};
use sdp_intents_owner_schemes::OwnerKind;

mod support;

use support::{book_at, lookup_of, owner_key, vault_at, REGISTRY, SLOT_HASHES};

const ED25519_BUNKER: &[u8] = include_bytes!("fixtures/devnet-bunker-ed25519.bin");
const ED25519_LOOKUP: &[u8] = include_bytes!("fixtures/devnet-lookup-ed25519.bin");
const ML_DSA_44_BUNKER: &[u8] = include_bytes!("fixtures/devnet-bunker-ml-dsa-44.bin");
const ML_DSA_44_LOOKUP: &[u8] = include_bytes!("fixtures/devnet-lookup-ml-dsa-44.bin");
const ML_DSA_44_KEY: &[u8] = include_bytes!("fixtures/devnet-owner-key-ml-dsa-44.bin");

/// Where the old layout holds its scope mode, its count, and the migration's step.
const OLD_SCOPE_MODE: usize = 8 + 324;
const OLD_COUNT: core::ops::Range<usize> = 408..412;
const OLD_MIGRATED_TO: core::ops::Range<usize> = 337..369;
const OLD_SWEPT: usize = 369;

const SOL: u64 = 1_000_000_000;
const OLD_VAULT_LAMPORTS: u64 = 2 * SOL;
const WRONG_ACCOUNT: u32 = 6000;
const WRONG_VERSION: u32 = 6006;
const WRONG_MIGRATION: u32 = 6021;

const TOKEN: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const TOKEN_2022: Address = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const ASSOCIATED_TOKEN: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

type Tested<T = ()> = Result<T, String>;

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// An old bunker, its vault's lookup, and the owner's key account for an ML-DSA-44 owner.
#[derive(Clone)]
struct Case {
    bunker: Vec<u8>,
    lookup: Option<Vec<u8>>,
    key: Option<&'static [u8]>,
}

impl Case {
    fn ed25519() -> Self {
        Self { bunker: ED25519_BUNKER.to_vec(), lookup: Some(ED25519_LOOKUP.to_vec()), key: None }
    }

    fn ml_dsa_44() -> Self {
        Self { bunker: ML_DSA_44_BUNKER.to_vec(), lookup: Some(ML_DSA_44_LOOKUP.to_vec()), key: Some(ML_DSA_44_KEY) }
    }

    fn owner(&self) -> Address {
        let owner = self.bunker.get(8..40).and_then(|bytes| bytes.first_chunk::<32>());

        Address::new_from_array(*owner.unwrap_or(&[0; 32]))
    }

    fn kind(&self) -> u8 {
        self.bunker.get(8 + 33).copied().unwrap_or(u8::MAX)
    }

    fn old_bunker(&self) -> Address {
        Address::find_program_address(&[b"bunker", self.owner().as_ref()], &bunker::ID).0
    }

    fn old_vault(&self) -> Address {
        Address::find_program_address(&[b"vault", self.owner().as_ref()], &bunker::ID).0
    }

    /// The bunker with `entries` in `mode`, in key order, as the old program stored them.
    fn with_scope(mut self, mode: LegacyScopeMode, entries: &[ScopeEntry]) -> Self {
        let mut sorted = entries.to_vec();
        sorted.sort_by_key(|entry| entry.key);
        let count = u32::try_from(sorted.len()).unwrap_or(0).to_le_bytes();
        self.bunker.truncate(OLD_COUNT.start);
        self.bunker.extend(count.iter().chain(sorted.iter().flat_map(bytemuck::bytes_of)));
        if let Some(byte) = self.bunker.get_mut(OLD_SCOPE_MODE) {
            *byte = mode.get();
        }

        self
    }
}

fn entry(name: &str, publisher: [u8; 32]) -> ScopeEntry {
    let rule = ScopeRule::parse(name).ok();

    rule.and_then(|rule| ScopeEntry::new(&rule, &sdp_intents_spec::Address(publisher)).ok()).unwrap_or(ScopeEntry {
        kind: 0,
        key: [0; 32],
        name_len: 0,
        name: [0; 94],
    })
}

fn admin_publisher() -> [u8; 32] {
    let seeds: [&[u8]; 2] = [b"org", &organization_name_hash(ADMIN_ORGANIZATION)];

    Address::find_program_address(&seeds, &REGISTRY).0.to_bytes()
}

fn old_entries() -> Vec<ScopeEntry> {
    ["org:ore.com", "interface:chewing.glass/token.transfer@^1"].map(|name| entry(name, [7; 32])).to_vec()
}

struct Chain {
    svm: LiteSVM,
    payer: Keypair,
    case: Case,
}

impl Chain {
    fn with(case: Case) -> Tested<Self> {
        let mut svm = support::svm()?;
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 100 * SOL).map_err(debug)?;
        let mut chain = Self { svm, payer, case };
        let case = chain.case.clone();
        chain.place(case.old_bunker(), &case.bunker, bunker::ID)?;
        if let Some(lookup) = &case.lookup {
            chain.place(lookup_of(&case.old_vault()), lookup, bunker::ID)?;
        }

        if let Some(key) = case.key {
            chain.place(owner_key(OWNER_ML_DSA_44, &case.owner()), key, bunker::ID)?;
        }

        chain.svm.airdrop(&case.old_vault(), OLD_VAULT_LAMPORTS).map_err(debug)?;
        Ok(chain)
    }

    fn place(&mut self, address: Address, data: &[u8], owner: Address) -> Tested {
        let account = solana_account::Account {
            lamports: self.svm.minimum_balance_for_rent_exemption(data.len()),
            data: data.to_vec(),
            owner,
            executable: false,
            rent_epoch: 0,
        };

        self.svm.set_account(address, account).map_err(debug)
    }

    fn data(&self, address: &Address) -> Option<Vec<u8>> {
        self.svm.get_account(address).map(|account| account.data).filter(|data| !data.is_empty())
    }

    fn lamports(&self, address: &Address) -> u64 {
        self.svm.get_balance(address).unwrap_or(0)
    }

    fn send(&mut self, instruction: Instruction, signers: &[&Keypair]) -> Tested {
        let blockhash = self.svm.latest_blockhash();
        let budget = compute_budget(1_400_000);
        let message = Message::new_with_blockhash(&[budget, instruction], Some(&self.payer.pubkey()), &blockhash);
        let signers: Vec<&Keypair> = core::iter::once(&self.payer).chain(signers.iter().copied()).collect();
        let transaction = VersionedTransaction::try_new(VersionedMessage::Legacy(message), &signers).map_err(debug)?;
        let sent = self.svm.send_transaction(transaction);
        self.svm.expire_blockhash();

        sent.map(drop).map_err(|failed| format!("{:?} {:?}", failed.err, failed.meta.logs))
    }

    /// Migrates the case's bunker to the bunker of a new create key, and returns that bunker.
    fn migrate(&mut self) -> Tested<Address> {
        let create_key = Keypair::new();
        self.send(migrate(&self.payer.pubkey(), &create_key.pubkey(), &self.case), &[&create_key])?;

        Ok(support::bunker_at(&create_key.pubkey()))
    }

    /// Opens a bunker of another owner, which no old bunker names.
    fn other_bunker(&mut self) -> Tested<Address> {
        let owner = Keypair::new();
        let open = support::open(&self.payer.pubkey(), &owner);
        let create_keys = support::create_keys(core::slice::from_ref(&open));
        self.send(open, &create_keys.iter().collect::<Vec<_>>())?;

        Ok(support::bunker_of(&owner.pubkey()))
    }

    fn sweep(&mut self, bunker: &Address, program: &Address, sweeps: &[TokenSweep]) -> Tested {
        let instruction = sweep(&self.payer.pubkey(), &self.case, bunker, program, sweeps);
        self.send(instruction, &[])
    }

    fn close(&mut self, bunker: &Address) -> Tested {
        self.send(close(&self.case, bunker), &[])
    }

    /// A mint of `program` and an old vault token account of it that holds `amount`.
    fn token(&mut self, program: Address, amount: u64) -> Tested<TokenSweep> {
        let (mint, source) = (Address::new_unique(), Address::new_unique());
        self.place(mint, &mint_data(), program)?;
        self.place(source, &token_data(&mint, &self.case.old_vault(), amount), program)?;

        Ok(TokenSweep { mint, source, destination: None })
    }
}

fn compute_budget(units: u32) -> Instruction {
    let program = Address::from_str_const("ComputeBudget111111111111111111111111111111");
    let data = [&[2][..], &units.to_le_bytes()].concat();

    Instruction { program_id: program, accounts: Vec::new(), data }
}

fn migrate(payer: &Address, create_key: &Address, case: &Case) -> Instruction {
    let bunker = support::bunker_at(create_key);
    let vault = vault_at(&bunker, 0);
    let accounts = vec![
        AccountMeta::new(*payer, true),
        AccountMeta::new_readonly(*create_key, true),
        AccountMeta::new(bunker, false),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
        AccountMeta::new_readonly(SLOT_HASHES, false),
        AccountMeta::new_readonly(vault, false),
        AccountMeta::new(book_at(&vault), false),
        AccountMeta::new_readonly(REGISTRY, false),
        AccountMeta::new(owner_key(case.kind(), &case.owner()), false),
        AccountMeta::new(lookup_of(&vault), false),
        AccountMeta::new(case.old_bunker(), false),
    ];
    let args = MigrateBunkerArgs { owner: case.owner(), kind: case.kind() };

    Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::MigrateBunker { args }.data() }
}

/// One old token account. `destination` replaces new vault 0's associated token account.
struct TokenSweep {
    mint: Address,
    source: Address,
    destination: Option<Address>,
}

fn associated(owner: &Address, mint: &Address, program: &Address) -> Address {
    Address::find_program_address(&[owner.as_ref(), program.as_ref(), mint.as_ref()], &ASSOCIATED_TOKEN).0
}

fn sweep(payer: &Address, case: &Case, bunker: &Address, program: &Address, sweeps: &[TokenSweep]) -> Instruction {
    let vault = vault_at(bunker, 0);
    let fixed = [
        AccountMeta::new(*payer, true),
        AccountMeta::new(case.old_bunker(), false),
        AccountMeta::new_readonly(case.old_vault(), false),
        AccountMeta::new_readonly(*bunker, false),
        AccountMeta::new(vault, false),
        AccountMeta::new_readonly(*program, false),
        AccountMeta::new_readonly(ASSOCIATED_TOKEN, false),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
    ];
    let triples = sweeps.iter().flat_map(|each| {
        let destination = each.destination.unwrap_or_else(|| associated(&vault, &each.mint, program));
        [
            AccountMeta::new_readonly(each.mint, false),
            AccountMeta::new(each.source, false),
            AccountMeta::new(destination, false),
        ]
    });
    let data = bunker::instruction::MigrateVaultTokens { owner: case.owner() }.data();

    Instruction { program_id: bunker::ID, accounts: fixed.into_iter().chain(triples).collect(), data }
}

fn close(case: &Case, bunker: &Address) -> Instruction {
    let accounts = vec![
        AccountMeta::new(case.old_bunker(), false),
        AccountMeta::new(case.old_vault(), false),
        AccountMeta::new(lookup_of(&case.old_vault()), false),
        AccountMeta::new_readonly(*bunker, false),
        AccountMeta::new(vault_at(bunker, 0), false),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
    ];
    let data = bunker::instruction::CloseMigratedBunker { owner: case.owner() }.data();

    Instruction { program_id: bunker::ID, accounts, data }
}

/// An initialized mint with 6 decimals and no authority.
fn mint_data() -> Vec<u8> {
    [&[0; 44][..], &[6, 1], &[0; 36]].concat()
}

/// An initialized token account of `mint` that `owner` holds, with `amount`.
fn token_data(mint: &Address, owner: &Address, amount: u64) -> Vec<u8> {
    [mint.as_ref(), owner.as_ref(), &amount.to_le_bytes(), &[0; 36], &[1], &[0; 56]].concat()
}

fn token_amount(data: &[u8]) -> Option<u64> {
    data.get(64..72).and_then(|bytes| bytes.try_into().ok()).map(u64::from_le_bytes)
}

fn refused_with(result: Tested, code: u32) -> Tested {
    let refused = result.err().ok_or("the instruction succeeded")?;
    match refused.contains(&format!("Custom({code})")) {
        true => Ok(()),
        false => Err(refused),
    }
}

/// Each devnet bunker moves to a bunker at its create key with the same owner, kind and age, fresh
/// nonces, an open scope, vault 0's lookup and label, and a place in the owner's key account. The
/// old header then names it.
#[test]
fn each_devnet_bunker_migrates() -> Tested {
    for case in [Case::ed25519(), Case::ml_dsa_44()] {
        let mut chain = Chain::with(case.clone())?;
        let new = chain.migrate()?;

        let data = chain.data(&new).ok_or("no bunker")?;
        let account = BunkerAccount::parse(&data).map_err(debug)?;
        let old = &case.bunker;
        assert_eq!(account.owner().0, case.owner().to_bytes());
        assert_eq!(account.owner_kind().get(), case.kind());
        assert_eq!(account.maximum().seconds(), 300);
        assert_eq!(account.scope().mode, ScopeMode::Open);
        assert!(account.scope().entries.is_empty());
        assert_ne!(old.get(8 + 34..8 + 66), Some(account.header().epoch.as_slice()));
        assert_ne!(old.get(8 + 66..8 + 322), Some(account.header().lanes.as_flattened()));

        let vault = vault_at(&new, 0);
        let lookup = chain.data(&lookup_of(&vault)).ok_or("no lookup")?;
        let lookup = WalletLookup::parse(&lookup).map_err(debug)?;
        assert_eq!((lookup.bunker().0, lookup.vault_index()), (new.to_bytes(), 0));
        let book = chain.data(&book_at(&vault)).ok_or("no book")?;
        assert!(book.windows(7).any(|window| window == b"Vault 0"));

        let kind = OwnerKind::try_from(case.kind()).map_err(debug)?;
        let key = chain.data(&owner_key(case.kind(), &case.owner())).ok_or("no key account")?;
        let listed = owned_bunkers(&key, kind).map_err(debug)?;
        assert_eq!(listed.iter().map(|bunker| bunker.0).collect::<Vec<_>>(), vec![new.to_bytes()]);
        if let Some(fixture) = case.key {
            assert_eq!(key.get(..fixture.len()), Some(fixture));
        }

        let old = chain.data(&case.old_bunker()).ok_or("no old bunker")?;
        assert_eq!(old.get(OLD_MIGRATED_TO), Some(new.as_ref()));
        assert_eq!(old.get(..OLD_MIGRATED_TO.start), case.bunker.get(..OLD_MIGRATED_TO.start));
    }

    Ok(())
}

/// Each old mode maps to its new mode, and the new entries are the old ones and the mode's admin
/// rules, in key order.
#[test]
fn each_old_mode_keeps_its_entries_and_gains_its_admin_rules() -> Tested {
    for mode in LegacyScopeMode::ALL {
        let case = Case::ed25519().with_scope(mode, &old_entries());
        let mut chain = Chain::with(case)?;
        let new = chain.migrate()?;

        let data = chain.data(&new).ok_or("no bunker")?;
        let account = BunkerAccount::parse(&data).map_err(debug)?;
        let migrated = mode.migrated();
        let mut expected = old_entries();
        expected.extend(migrated.admin_rules.iter().map(|rule| entry(rule, admin_publisher())));
        expected.sort_by_key(|entry| entry.key);
        assert_eq!(account.scope().mode, migrated.mode, "{mode:?}");
        assert_eq!(account.scope().entries, expected.as_slice(), "{mode:?}");
    }

    Ok(())
}

#[test]
fn a_second_migration_refuses() -> Tested {
    let mut chain = Chain::with(Case::ml_dsa_44())?;
    chain.migrate()?;
    let old = chain.data(&chain.case.old_bunker());

    refused_with(chain.migrate().map(drop), WRONG_MIGRATION)?;
    assert_eq!(chain.data(&chain.case.old_bunker()), old);

    Ok(())
}

/// The args must name the old bunker's own owner and kind.
#[test]
fn a_migration_names_the_old_bunkers_own_owner() -> Tested {
    let mut chain = Chain::with(Case::ed25519())?;
    let create_key = Keypair::new();
    let mut other_kind = migrate(&chain.payer.pubkey(), &create_key.pubkey(), &chain.case);
    let args = MigrateBunkerArgs { owner: chain.case.owner(), kind: OWNER_ML_DSA_44 };
    other_kind.data = bunker::instruction::MigrateBunker { args }.data();
    other_kind.accounts[8].pubkey = owner_key(OWNER_ML_DSA_44, &chain.case.owner());

    refused_with(chain.send(other_kind, &[&create_key]), WRONG_ACCOUNT)?;
    assert_eq!(chain.data(&chain.case.old_bunker()), Some(chain.case.bunker.clone()));
    assert_eq!(chain.case.kind(), OWNER_ED25519);

    Ok(())
}

#[test]
fn a_sweep_before_the_migration_refuses() -> Tested {
    let mut chain = Chain::with(Case::ed25519())?;
    let other = chain.other_bunker()?;
    let token = chain.token(TOKEN, 5)?;

    refused_with(chain.sweep(&other, &TOKEN, &[token]), WRONG_MIGRATION)
}

/// A sweep names the bunker that the old header names, and that bunker's vault 0 token account.
#[test]
fn a_sweep_to_another_destination_refuses() -> Tested {
    let mut chain = Chain::with(Case::ed25519())?;
    let new = chain.migrate()?;
    let other = chain.other_bunker()?;
    let token = chain.token(TOKEN, 5)?;
    let to_other = chain.token(TOKEN, 5)?;
    refused_with(chain.sweep(&other, &TOKEN, &[to_other]), WRONG_MIGRATION)?;

    let elsewhere = associated(&vault_at(&other, 0), &token.mint, &TOKEN);
    let misdirected = TokenSweep { destination: Some(elsewhere), ..token };
    refused_with(chain.sweep(&new, &TOKEN, &[misdirected]), WRONG_ACCOUNT)
}

/// The sweep moves each full balance to new vault 0's associated token account, closes the old
/// account with its rent to new vault 0, and can run again.
#[test]
fn the_sweep_moves_spl_and_token_2022_balances() -> Tested {
    let mut chain = Chain::with(Case::ml_dsa_44())?;
    let new = chain.migrate()?;
    let vault = vault_at(&new, 0);

    for (program, amount) in [(TOKEN, 1_234_567), (TOKEN_2022, 89), (TOKEN, 0)] {
        let token = chain.token(program, amount)?;
        let rent = chain.lamports(&token.source);
        let before = chain.lamports(&vault);
        let (mint, source) = (token.mint, token.source);
        chain.sweep(&new, &program, &[token])?;

        let destination = chain.data(&associated(&vault, &mint, &program)).ok_or("no destination")?;
        assert_eq!(token_amount(&destination), Some(amount));
        assert_eq!(destination.get(32..64), Some(vault.as_ref()));
        assert_eq!(chain.data(&source), None);
        assert_eq!(chain.lamports(&vault), before + rent);
    }

    chain.sweep(&new, &TOKEN, &[])?;
    let old = chain.data(&chain.case.old_bunker()).ok_or("no old bunker")?;
    assert_eq!(old.get(OLD_SWEPT), Some(&1));

    Ok(())
}

#[test]
fn a_close_before_the_sweeps_refuses() -> Tested {
    let mut chain = Chain::with(Case::ed25519())?;
    let other = chain.other_bunker()?;
    refused_with(chain.close(&other), WRONG_MIGRATION)?;

    let new = chain.migrate()?;
    refused_with(chain.close(&new), WRONG_MIGRATION)?;
    chain.sweep(&new, &TOKEN, &[])?;
    refused_with(chain.close(&other), WRONG_MIGRATION)
}

/// The close moves the old vault's lamports and the rent of the old bunker and lookup to new vault
/// 0, and leaves no old account. A vault without a lookup closes too.
#[test]
fn the_close_moves_every_lamport_to_new_vault_0() -> Tested {
    for case in [Case::ed25519(), Case::ml_dsa_44(), Case { lookup: None, ..Case::ed25519() }] {
        let mut chain = Chain::with(case.clone())?;
        let new = chain.migrate()?;
        chain.sweep(&new, &TOKEN, &[])?;
        let vault = vault_at(&new, 0);
        let old_lookup = lookup_of(&case.old_vault());
        let moved = [case.old_vault(), case.old_bunker(), old_lookup]
            .iter()
            .map(|address| chain.lamports(address))
            .sum::<u64>();
        let before = chain.lamports(&vault);

        chain.close(&new)?;

        assert_eq!(chain.lamports(&vault), before + moved);
        for address in [case.old_vault(), case.old_bunker(), old_lookup] {
            assert_eq!(chain.lamports(&address), 0);
            assert_eq!(chain.data(&address), None);
        }

        let data = chain.data(&new).ok_or("no bunker")?;
        BunkerAccount::parse(&data).map_err(debug)?;
    }

    Ok(())
}

/// A bunker that `open` creates at the create key of its own Ed25519 owner sits at the old address
/// of that owner. Its length is not one of the old layout, so the migration refuses it.
#[test]
fn an_opened_bunker_at_an_old_address_refuses() -> Tested {
    let mut chain = Chain::with(Case::ed25519())?;
    let owner = Keypair::new();
    chain.send(support::open_at(&chain.payer.pubkey(), &owner.pubkey(), &owner), &[&owner])?;
    let opened = support::bunker_at(&owner.pubkey());
    let data = chain.data(&opened).ok_or("no bunker")?;
    let case = Case { bunker: data.clone(), lookup: None, key: None };
    assert_eq!(case.old_bunker(), opened);

    let create_key = Keypair::new();
    let instruction = migrate(&chain.payer.pubkey(), &create_key.pubkey(), &case);
    refused_with(chain.send(instruction, &[&create_key]), WRONG_VERSION)?;
    assert_eq!(chain.data(&opened), Some(data));

    Ok(())
}
