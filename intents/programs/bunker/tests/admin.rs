//! The admin instructions take no owner signature. Their only authority is the signature of a vault
//! of the bunker, which only `execute` gives, so a direct call that the vault does not sign fails,
//! and so does a call that another key signs in the vault's place. The registry's tests run each
//! admin intent through `execute` (`programs/registry/tests/registry/squads/admin.rs`).

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id, InstructionData};
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use bunker::OWNER_ED25519;

mod support;

const SOL: u64 = 1_000_000_000;

type Tested<T = ()> = Result<T, String>;

/// An opened bunker, and the accounts of each admin instruction with the vault at `vault`.
struct Opened {
    svm: anchor_v2_testing::litesvm::LiteSVM,
    relayer: Keypair,
    owner: Keypair,
}

impl Opened {
    fn new() -> Tested<Self> {
        let mut svm = support::svm()?;
        let relayer = Keypair::new();
        svm.airdrop(&relayer.pubkey(), 10 * SOL).map_err(debug)?;
        let owner = Keypair::new();
        let mut opened = Self { svm, relayer, owner };
        let open = support::open(&opened.relayer.pubkey(), &opened.owner);
        let create_key = support::create_key(&opened.owner.pubkey());
        opened.send(open, &[&create_key])?;

        Ok(opened)
    }

    fn bunker(&self) -> Address {
        support::bunker_of(&self.owner.pubkey())
    }

    /// Each admin instruction of the bunker, with `vault` in the vault's place, signing when
    /// `signs`.
    fn admin_calls(&self, vault: &Address, signs: bool) -> [Instruction; 5] {
        let bunker = AccountMeta::new(self.bunker(), false);
        let vault_meta = AccountMeta { pubkey: *vault, is_signer: signs, is_writable: true };
        let system = AccountMeta::new_readonly(anchor_lang::programs::System::id(), false);
        let new_owner = Keypair::new().pubkey();
        let new_vault = support::vault_at(&self.bunker(), 1);
        let call = |accounts: Vec<AccountMeta>, data: Vec<u8>| Instruction { program_id: bunker::ID, accounts, data };

        [
            call(
                vec![
                    bunker.clone(),
                    vault_meta.clone(),
                    AccountMeta::new(support::owner_key(OWNER_ED25519, &self.owner.pubkey()), false),
                    AccountMeta::new(support::owner_key(OWNER_ED25519, &new_owner), false),
                    system.clone(),
                ],
                bunker::instruction::SetOwner {
                    args: bunker::SetOwnerArgs { vault_index: 0, owner: new_owner, owner_kind: OWNER_ED25519 },
                }
                .data(),
            ),
            call(
                vec![bunker.clone(), vault_meta.clone()],
                bunker::instruction::Configure {
                    args: bunker::ConfigureArgs { vault_index: 0, max_message_age_seconds: 86_400 },
                }
                .data(),
            ),
            call(
                vec![bunker.clone(), vault_meta.clone(), system.clone()],
                bunker::instruction::WidenScope {
                    args: bunker::WidenScopeArgs {
                        vault_index: 0,
                        add: vec!["org:ore.com".to_owned()],
                        mode: "open".to_owned(),
                    },
                }
                .data(),
            ),
            call(
                vec![bunker.clone(), vault_meta.clone(), system.clone()],
                bunker::instruction::NarrowScope {
                    args: bunker::NarrowScopeArgs { vault_index: 0, remove: Vec::new(), mode: "scoped".to_owned() },
                }
                .data(),
            ),
            call(
                vec![
                    AccountMeta::new_readonly(self.bunker(), false),
                    vault_meta,
                    AccountMeta::new_readonly(new_vault, false),
                    AccountMeta::new(support::lookup_of(&new_vault), false),
                    AccountMeta::new(support::book_at(&new_vault), false),
                    AccountMeta::new_readonly(support::REGISTRY, false),
                    system,
                ],
                bunker::instruction::AddVault { args: bunker::AddVaultArgs { vault_index: 0, index: 1 } }.data(),
            ),
        ]
    }

    fn send(&mut self, instruction: Instruction, signers: &[&Keypair]) -> Tested {
        let blockhash = self.svm.latest_blockhash();
        let signers: Vec<&Keypair> = core::iter::once(&self.relayer).chain(signers.iter().copied()).collect();
        let message = Message::new_with_blockhash(&[instruction], Some(&self.relayer.pubkey()), &blockhash);
        let transaction = VersionedTransaction::try_new(VersionedMessage::Legacy(message), &signers).map_err(debug)?;
        let sent = self.svm.send_transaction(transaction);
        self.svm.expire_blockhash();

        sent.map(drop).map_err(|failed| format!("{:?}", failed.err))
    }
}

#[test]
fn an_admin_call_that_the_vault_does_not_sign_is_refused() -> Tested {
    let mut opened = Opened::new()?;
    let vault = support::vault_of(&opened.owner.pubkey());
    let before = opened.svm.get_account(&opened.bunker()).ok_or("no bunker")?.data;

    for call in opened.admin_calls(&vault, false) {
        assert!(opened.send(call.clone(), &[]).is_err(), "{:?}", call.data.get(..8));
    }

    assert_eq!(opened.svm.get_account(&opened.bunker()).ok_or("no bunker")?.data, before);

    Ok(())
}

/// A key that signs in the vault's place is not the vault's PDA, so the seeds refuse it.
#[test]
fn an_admin_call_that_another_key_signs_is_refused() -> Tested {
    let mut opened = Opened::new()?;
    let impostor = Keypair::new();
    opened.svm.airdrop(&impostor.pubkey(), SOL).map_err(debug)?;
    let before = opened.svm.get_account(&opened.bunker()).ok_or("no bunker")?.data;

    for call in opened.admin_calls(&impostor.pubkey(), true) {
        let refused = opened.send(call.clone(), &[&impostor]).err().unwrap_or_default();
        assert!(refused.contains("InvalidSeeds"), "{:?}: {refused}", call.data.get(..8));
    }

    assert_eq!(opened.svm.get_account(&opened.bunker()).ok_or("no bunker")?.data, before);

    Ok(())
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Each admin recipe reads the bunker and the vault's index from the signing vault's
/// `WalletLookupV1`, and the old owner's seeds from the bunker. Each read names a field by its
/// offset after the discriminator, so the layouts and the definitions change together.
#[test]
fn the_admin_recipes_read_the_fields_of_the_lookup_and_the_bunker() {
    use sdp_intents_bunker_text::{BUNKER_OWNER_KIND_OFFSET, BUNKER_SEED};

    const DEFINITIONS: [&str; 6] = [
        include_str!("../../../definitions/bunker/implementations/bunker/owner/set/ed25519.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/owner/set/mlDsa44.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/settings/configure.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/scope/widen.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/scope/narrow.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/vault/add.json"),
    ];
    const LOOKUP_BUNKER: usize = 8 + core::mem::offset_of!(bunker::WalletLookupV1, bunker);
    const LOOKUP_INDEX: usize = 8 + core::mem::offset_of!(bunker::WalletLookupV1, vault_index);
    const BUNKER_OWNER: usize = 8 + core::mem::offset_of!(bunker::BunkerV1, owner);
    const BUNKER_KIND: usize = 8 + BUNKER_OWNER_KIND_OFFSET;
    let (lookup_bunker, lookup_index, bunker_owner, bunker_owner_kind) =
        (LOOKUP_BUNKER, LOOKUP_INDEX, BUNKER_OWNER, BUNKER_KIND);
    let read = |account: &str, offset: usize| {
        format!(r#""account": "{{accounts.{account}}}", "owner": "{}", "offset": "{offset}""#, bunker::ID)
    };

    assert_eq!([lookup_bunker, lookup_index, bunker_owner, bunker_owner_kind], [9, 41, 8, 41]);
    assert_eq!(BUNKER_SEED, b"bunker");
    for definition in DEFINITIONS {
        let reads = definition.matches(r#""read": {"#).count();
        let lookup_reads =
            [lookup_bunker, lookup_index].map(|offset| definition.matches(&read("lookup", offset)).count());
        let bunker_reads =
            [bunker_owner, bunker_owner_kind].map(|offset| definition.matches(&read("bunker", offset)).count());

        assert_eq!(lookup_reads, [1, 1], "{definition}");
        assert_eq!(Some(reads), bunker_reads.iter().sum::<usize>().checked_add(2), "{definition}");
    }

    let [ed25519, ml_dsa_44, ..] = DEFINITIONS;
    for set_owner in [ed25519, ml_dsa_44] {
        assert!(set_owner.contains(&read("bunker", bunker_owner)), "{set_owner}");
        assert!(set_owner.contains(&read("bunker", bunker_owner_kind)), "{set_owner}");
    }
}

/// Each admin recipe calls the instruction by its Anchor discriminator.
#[test]
fn the_admin_recipes_name_the_instruction_discriminators() {
    use anchor_lang::Discriminator;

    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let pairs = [
        (
            include_str!("../../../definitions/bunker/implementations/bunker/owner/set/ed25519.json"),
            bunker::instruction::SetOwner::DISCRIMINATOR,
        ),
        (
            include_str!("../../../definitions/bunker/implementations/bunker/owner/set/mlDsa44.json"),
            bunker::instruction::SetOwner::DISCRIMINATOR,
        ),
        (
            include_str!("../../../definitions/bunker/implementations/bunker/settings/configure.json"),
            bunker::instruction::Configure::DISCRIMINATOR,
        ),
        (
            include_str!("../../../definitions/bunker/implementations/bunker/scope/widen.json"),
            bunker::instruction::WidenScope::DISCRIMINATOR,
        ),
        (
            include_str!("../../../definitions/bunker/implementations/bunker/scope/narrow.json"),
            bunker::instruction::NarrowScope::DISCRIMINATOR,
        ),
        (
            include_str!("../../../definitions/bunker/implementations/bunker/vault/add.json"),
            bunker::instruction::AddVault::DISCRIMINATOR,
        ),
    ];

    for (definition, discriminator) in pairs {
        let segment = format!(r#"{{ "value": "{}", "encoding": "hex" }}"#, hex(discriminator));
        assert!(definition.contains(&segment), "{segment} in {definition}");
    }
}
