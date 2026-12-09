//! `migrate_bunker` against `BunkerV2` accounts and wallet lookups that devnet held on 2026-12-09.
//! Devnet held no bunker with scope entries, so one case adds two entries to a devnet bunker in the
//! `BunkerV2` layout. Another gives a devnet lookup a configured age.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Discriminator, Id, InstructionData};
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use bunker::{BunkerV1, OwnerSignatureArgs, OwnerSignatureSource, BUNKER_SEED, VAULT_SEED, WALLET_LOOKUP_SEED};
use sdp_intents_bunker_text::{
    BunkerAccount, MessageAge, ScopeEntry, ScopeMode, ScopeRule, WalletLookup, SIGNATURE_BUFFER_SEED,
};

mod support;

use support::pda;

const ML_DSA_44_BUNKER: &[u8] = include_bytes!("fixtures/devnet-bunker-ml-dsa-44.bin");
const ML_DSA_44_LOOKUP: &[u8] = include_bytes!("fixtures/devnet-lookup-ml-dsa-44.bin");
const ED25519_BUNKER: &[u8] = include_bytes!("fixtures/devnet-bunker-ed25519.bin");
const ED25519_LOOKUP: &[u8] = include_bytes!("fixtures/devnet-lookup-ed25519.bin");

/// The `BunkerV2` layout: the header after the discriminator, then the count and the entries.
const V2_HEADER: core::ops::Range<usize> = 8..336;
const V2_SCOPE_MODE: usize = 8 + 324;
const V2_COUNT: core::ops::Range<usize> = 336..340;
const V2_ENTRIES: usize = 340;
const LOOKUP_AGE: core::ops::Range<usize> = 42..46;

const SOL: u64 = 1_000_000_000;

type Tested<T = ()> = Result<T, String>;

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// A `BunkerV2` account and the vault's lookup, if it has one.
#[derive(Clone)]
struct Case {
    bunker: Vec<u8>,
    lookup: Option<Vec<u8>>,
}

impl Case {
    fn owner(&self) -> Tested<Address> {
        let owner = self.bunker.get(8..40).and_then(|bytes| bytes.first_chunk::<32>()).ok_or("no owner")?;

        Ok(Address::new_from_array(*owner))
    }

    fn lookup_age(&self) -> Option<u32> {
        let age = self.lookup.as_ref()?.get(LOOKUP_AGE)?.first_chunk::<4>()?;

        Some(u32::from_le_bytes(*age))
    }

    fn with_age(mut self, seconds: u32) -> Tested<Self> {
        let lookup = self.lookup.as_mut().ok_or("no lookup")?;
        lookup.get_mut(LOOKUP_AGE).ok_or("no age")?.copy_from_slice(&seconds.to_le_bytes());

        Ok(self)
    }

    /// The bunker with `entries` in the scoped mode, as the `BunkerV2` program stored them.
    fn with_entries(mut self, entries: &[ScopeEntry]) -> Tested<Self> {
        let mut sorted = entries.to_vec();
        sorted.sort_by_key(|entry| entry.key);
        *self.bunker.get_mut(V2_SCOPE_MODE).ok_or("no mode")? = ScopeMode::Scoped.get();
        let count = u32::try_from(sorted.len()).map_err(debug)?.to_le_bytes();
        self.bunker.get_mut(V2_COUNT).ok_or("no count")?.copy_from_slice(&count);
        self.bunker.extend(sorted.iter().flat_map(bytemuck::bytes_of));

        Ok(self)
    }
}

fn devnet_cases() -> Tested<Vec<Case>> {
    let ml_dsa_44 = Case { bunker: ML_DSA_44_BUNKER.to_vec(), lookup: Some(ML_DSA_44_LOOKUP.to_vec()) };
    let ed25519 = Case { bunker: ED25519_BUNKER.to_vec(), lookup: Some(ED25519_LOOKUP.to_vec()) };
    let publisher = sdp_intents_spec::Address([7; 32]);
    let entries = ["org:ore.com", "interface:chewing.glass/token.transfer@^1"].map(|name| {
        ScopeRule::parse(name).map_err(debug).and_then(|rule| ScopeEntry::new(&rule, &publisher).map_err(debug))
    });
    let entries = entries.into_iter().collect::<Tested<Vec<_>>>()?;

    Ok(vec![
        ml_dsa_44.clone(),
        ed25519.clone(),
        ed25519.clone().with_entries(&entries)?,
        ml_dsa_44.with_age(86_400)?,
        Case { lookup: None, ..ed25519 },
    ])
}

struct Chain {
    svm: LiteSVM,
    payer: Keypair,
}

impl Chain {
    fn with(case: &Case) -> Tested<Self> {
        let mut svm = support::svm()?;
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10 * SOL).map_err(debug)?;
        let mut chain = Self { svm, payer };
        let owner = case.owner()?;
        chain.place(pda(BUNKER_SEED, &owner), &case.bunker)?;
        if let Some(lookup) = &case.lookup {
            chain.place(lookup_address(&owner), lookup)?;
        }

        Ok(chain)
    }

    fn place(&mut self, address: Address, data: &[u8]) -> Tested {
        let account = solana_account::Account {
            lamports: self.svm.minimum_balance_for_rent_exemption(data.len()),
            data: data.to_vec(),
            owner: bunker::ID,
            executable: false,
            rent_epoch: 0,
        };

        self.svm.set_account(address, account).map_err(debug)
    }

    fn data(&self, address: &Address) -> Tested<Vec<u8>> {
        Ok(self.svm.get_account(address).ok_or("no account")?.data)
    }

    fn send(&mut self, instruction: Instruction) -> Tested {
        let blockhash = self.svm.latest_blockhash();
        let message = Message::new_with_blockhash(&[instruction], Some(&self.payer.pubkey()), &blockhash);
        let transaction =
            VersionedTransaction::try_new(VersionedMessage::Legacy(message), &[&self.payer]).map_err(debug)?;
        let sent = self.svm.send_transaction(transaction);
        self.svm.expire_blockhash();

        sent.map(drop).map_err(|failed| format!("{:?}", failed.err))
    }

    fn migrate(&self, owner: &Address) -> Instruction {
        migrate(&self.payer.pubkey(), owner)
    }
}

fn lookup_address(owner: &Address) -> Address {
    Address::find_program_address(&[WALLET_LOOKUP_SEED, pda(VAULT_SEED, owner).as_ref()], &bunker::ID).0
}

fn migrate(payer: &Address, owner: &Address) -> Instruction {
    let accounts = vec![
        AccountMeta::new(*payer, true),
        AccountMeta::new(pda(BUNKER_SEED, owner), false),
        AccountMeta::new_readonly(pda(VAULT_SEED, owner), false),
        AccountMeta::new(lookup_address(owner), false),
        AccountMeta::new_readonly(anchor_lang::programs::System::id(), false),
    ];

    Instruction { program_id: bunker::ID, accounts, data: bunker::instruction::MigrateBunker { owner: *owner }.data() }
}

#[test]
fn the_discriminators_are_the_anchor_names() {
    let v2 = anchor_lang::sha256(b"account:BunkerV2");

    assert_eq!(BunkerV1::DISCRIMINATOR, sdp_intents_bunker_text::BUNKER_DISCRIMINATOR);
    assert_eq!(ED25519_BUNKER.get(..8), v2.get(..8));
    assert_eq!(ML_DSA_44_BUNKER.get(..8), v2.get(..8));
}

/// Each bunker reads back as a `BunkerV1` with the same owner, kind, nonces, bumps and scope, and
/// with the age that its lookup held. The lookup then holds zero age bytes and the same owner.
#[test]
fn each_devnet_bunker_migrates_with_its_state_and_its_lookups_age() -> Tested {
    for case in devnet_cases()? {
        let owner = case.owner()?;
        let mut chain = Chain::with(&case)?;
        chain.send(chain.migrate(&owner))?;

        let address = pda(BUNKER_SEED, &owner);
        let data = chain.data(&address)?;
        let account = BunkerAccount::parse(&data).map_err(debug)?;
        let header = account.header();
        let old_header = case.bunker.get(V2_HEADER).ok_or("no header")?;
        let expected_age = case.lookup_age().filter(|age| *age != 0).unwrap_or(MessageAge::DEFAULT.seconds());

        assert_eq!(account.owner().0, owner.to_bytes());
        assert_eq!(old_header.get(33), Some(&header.owner_kind));
        assert_eq!(old_header.get(34..66), Some(header.epoch.as_slice()));
        assert_eq!(old_header.get(66..322), Some(header.lanes.as_flattened()));
        assert_eq!(old_header.get(322..325), Some([header.bump, header.vault_bump, header.scope_mode].as_slice()));
        assert_eq!(case.bunker.get(V2_COUNT), data.get(408..412));
        let entries: &[u8] = bytemuck::cast_slice(account.scope().entries);
        assert_eq!(case.bunker.get(V2_ENTRIES..), Some(entries));
        assert_eq!(account.maximum().seconds(), expected_age);
        assert!(
            chain.svm.get_balance(&address).unwrap_or(0) >= chain.svm.minimum_balance_for_rent_exemption(data.len())
        );

        if let Some(lookup) = &case.lookup {
            let migrated = chain.data(&lookup_address(&owner))?;
            assert_eq!(WalletLookup::parse(&migrated).map_err(debug)?.owner().0, owner.to_bytes());
            assert_eq!(migrated.get(LOOKUP_AGE), Some([0; 4].as_slice()));
            assert_eq!(migrated.get(..42), lookup.get(..42));
        }
    }

    Ok(())
}

/// A second migration of a `BunkerV1` succeeds and changes no byte of the bunker or the lookup.
#[test]
fn a_second_migration_changes_nothing() -> Tested {
    for case in devnet_cases()? {
        let owner = case.owner()?;
        let mut chain = Chain::with(&case)?;
        chain.send(chain.migrate(&owner))?;
        let bunker = chain.data(&pda(BUNKER_SEED, &owner))?;
        let lookup = chain.svm.get_account(&lookup_address(&owner)).map(|account| account.data);

        chain.send(chain.migrate(&owner))?;

        assert_eq!(chain.data(&pda(BUNKER_SEED, &owner))?, bunker);
        assert_eq!(chain.svm.get_account(&lookup_address(&owner)).map(|account| account.data), lookup);
    }

    Ok(())
}

/// The seeds bind the bunker, the vault and the lookup to the owner in the args.
#[test]
fn a_migration_names_the_bunkers_own_accounts() -> Tested {
    let cases = devnet_cases()?;
    let case = cases.first().ok_or("no case")?;
    let owner = case.owner()?;
    let mut chain = Chain::with(case)?;

    let mut wrong_lookup = chain.migrate(&owner);
    if let Some(meta) = wrong_lookup.accounts.get_mut(3) {
        meta.pubkey = lookup_address(&Address::new_unique());
    }
    assert!(chain.send(wrong_lookup).is_err());

    let mut other_owner = chain.migrate(&owner);
    other_owner.data = bunker::instruction::MigrateBunker { owner: Address::new_unique() }.data();
    assert!(chain.send(other_owner).is_err());
    assert_eq!(chain.data(&pda(BUNKER_SEED, &owner))?, case.bunker);

    chain.send(chain.migrate(&owner))
}

/// Every instruction that reads a bunker refuses a `BunkerV2` before its handler runs, and leaves
/// the account as it was. A `BunkerV2` without entries is shorter than a `BunkerV1`, and one with
/// entries has another discriminator. `close_signature_buffer` names a bunker only for the
/// buffer's seeds.
#[test]
fn a_v2_bunker_is_refused_by_every_instruction_but_the_migration() -> Tested {
    let cases = devnet_cases()?;
    let unscoped_and_scoped = [(cases.get(1), "AccountDataTooSmall"), (cases.get(2), "InvalidAccountData")];

    for (case, refusal) in unscoped_and_scoped {
        let case = case.ok_or("no case")?;
        let owner = case.owner()?;
        let mut chain = Chain::with(case)?;
        let payer = chain.payer.pubkey();

        for (name, instruction) in v2_readers(&payer, &owner) {
            let refused = chain.send(instruction).err().ok_or(format!("{name} accepts a BunkerV2"))?;
            let expected = if name == "open" { "Custom(0)" } else { refusal };
            assert!(refused.contains(expected), "{name}: {refused}");
            assert_eq!(chain.data(&pda(BUNKER_SEED, &owner))?, case.bunker, "{name}");
        }

        chain.send(chain.migrate(&owner))?;
    }

    Ok(())
}

/// Each instruction that takes the bunker, with arguments that its handler would refuse. The
/// account's load refuses first.
fn v2_readers(payer: &Address, owner: &Address) -> Vec<(&'static str, Instruction)> {
    [signed_readers(owner), paid_readers(payer, owner)].concat()
}

fn signature() -> OwnerSignatureArgs<'static> {
    OwnerSignatureArgs { kind: 0, bytes: &[0; 64] }
}

fn instruction(accounts: Vec<AccountMeta>, data: Vec<u8>) -> Instruction {
    Instruction { program_id: bunker::ID, accounts, data }
}

/// The instructions that carry the owner's signature.
fn signed_readers(owner: &Address) -> Vec<(&'static str, Instruction)> {
    let (bunker_address, vault) = (AccountMeta::new(pda(BUNKER_SEED, owner), false), pda(VAULT_SEED, owner));
    let no_key = support::no_owner_key();
    let system = AccountMeta::new_readonly(anchor_lang::programs::System::id(), false);
    let (issued_at, expires_at, envelope) = (0, 1, Vec::new());

    let configure = bunker::ConfigureArgs {
        max_message_age_seconds: 300,
        issued_at,
        expires_at,
        envelope: Vec::new(),
        signature: signature(),
    };
    let cancel = bunker::CancelArgs { lane: None, envelope: Vec::new(), signature: signature() };
    let scope = bunker::ScopeArgs {
        add: Vec::new(),
        remove: Vec::new(),
        mode: 1,
        issued_at,
        expires_at,
        envelope,
        signature: signature(),
    };
    let execute = bunker::ExecuteArgs {
        relay_fee: None,
        invocation: &[],
        issued_at,
        lane: 0,
        nonce: [0; 32],
        envelope: &[],
        signature: OwnerSignatureSource::Args(signature()),
    };
    let read_vault = AccountMeta::new_readonly(vault, false);
    let registry = AccountMeta::new_readonly(support::REGISTRY, false);

    vec![
        (
            "configure",
            instruction(
                vec![bunker_address.clone(), read_vault.clone(), no_key.clone()],
                bunker::instruction::Configure { args: configure }.data(),
            ),
        ),
        (
            "cancel",
            instruction(
                vec![bunker_address.clone(), read_vault, no_key.clone()],
                bunker::instruction::Cancel { args: cancel }.data(),
            ),
        ),
        (
            "scope",
            instruction(
                vec![bunker_address.clone(), AccountMeta::new(vault, false), system, no_key.clone()],
                bunker::instruction::Scope { args: scope }.data(),
            ),
        ),
        (
            "execute",
            instruction(
                vec![bunker_address, AccountMeta::new(vault, false), registry, no_key.clone(), no_key],
                bunker::instruction::Execute { args: execute }.data(),
            ),
        ),
    ]
}

/// The instructions that a payer sends without the owner.
fn paid_readers(payer: &Address, owner: &Address) -> Vec<(&'static str, Instruction)> {
    let bunker_address = pda(BUNKER_SEED, owner);
    let system = AccountMeta::new_readonly(anchor_lang::programs::System::id(), false);
    let buffer =
        Address::find_program_address(&[SIGNATURE_BUFFER_SEED, bunker_address.as_ref(), payer.as_ref()], &bunker::ID).0;
    let open = bunker::OpenArgs { owner: *owner, kind: 0, envelope: Vec::new(), signature: signature() };
    let register = vec![
        AccountMeta::new(*payer, true),
        AccountMeta::new_readonly(bunker_address, false),
        AccountMeta::new_readonly(pda(VAULT_SEED, owner), false),
        AccountMeta::new(lookup_address(owner), false),
        system.clone(),
    ];
    let write = vec![
        AccountMeta::new(*payer, true),
        AccountMeta::new_readonly(bunker_address, false),
        AccountMeta::new(buffer, false),
        system,
    ];

    vec![
        ("register_wallet", instruction(register, support::discriminator("register_wallet").to_vec())),
        (
            "write_signature_buffer",
            instruction(write, bunker::instruction::WriteSignatureBuffer { signature: signature() }.data()),
        ),
        ("open", support::open_with(payer, open, support::no_owner_key())),
    ]
}

/// A bunker that `open` creates is a `BunkerV1` with the default age, so its migration changes
/// nothing.
#[test]
fn an_opened_bunker_needs_no_migration() -> Tested {
    let mut svm = support::svm()?;
    let (payer, owner) = (Keypair::new(), Keypair::new());
    svm.airdrop(&payer.pubkey(), 10 * SOL).map_err(debug)?;
    let mut chain = Chain { svm, payer };
    chain.send(support::open(&chain.payer.pubkey(), &owner))?;
    let address = pda(BUNKER_SEED, &owner.pubkey());
    let opened = chain.data(&address)?;
    let account = BunkerAccount::parse(&opened).map_err(debug)?;
    assert_eq!(account.maximum(), MessageAge::DEFAULT);
    assert_eq!(Some(opened.len()), sdp_intents_bunker_text::bunker_account_len(0));

    chain.send(chain.migrate(&owner.pubkey()))?;
    assert_eq!(chain.data(&address)?, opened);

    Ok(())
}
