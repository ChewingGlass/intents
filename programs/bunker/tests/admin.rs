//! The admin instructions take no owner signature. Without a config authority, their only authority
//! is the signature of a vault of the bunker, which only `execute` gives, so a direct call that the
//! vault does not sign fails, and so does a call that another key signs in the vault's place. With a
//! config authority, that key calls each one directly. The new owner's accept of a proposal is not
//! an admin call (`rotation.rs`). The registry's tests run each admin intent through `execute`
//! (`programs/registry/tests/registry/squads/admin.rs`).

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, Id, InstructionData};
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use bunker::OWNER_ED25519;
use sdp_intents_bunker_text::{BunkerAccount, ConfigAuthority, BUNKER_CONFIG_AUTHORITY_OFFSET};

mod support;

const SOL: u64 = 1_000_000_000;
const BAD_DATA: u32 = 6001;
const NO_SETTINGS_CHANGE: u32 = 6019;
const WRONG_AUTHORITY: u32 = 6021;

type Tested<T = ()> = Result<T, String>;

/// An opened bunker.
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

    /// Each admin instruction of the bunker, with `vault` in the authority's place, signing when
    /// `signs`. The second clears the proposal of the first. The last one hands the config to a new
    /// key.
    fn admin_calls(&self, vault: &Address, signs: bool) -> [Instruction; 7] {
        let bunker = AccountMeta::new(self.bunker(), false);
        let vault_meta = AccountMeta { pubkey: *vault, is_signer: signs, is_writable: true };
        let system = AccountMeta::new_readonly(anchor_lang::programs::System::id(), false);
        let new_vault = support::vault_at(&self.bunker(), 1);
        let call = |accounts: Vec<AccountMeta>, data: Vec<u8>| Instruction { program_id: bunker::ID, accounts, data };

        let proposal = bunker::ProposeOwnerArgs {
            vault_index: 0,
            owner: Keypair::new().pubkey(),
            owner_kind: OWNER_ED25519,
            expires_at: self.now().saturating_add(3_600),
        };

        [
            call(vec![bunker.clone(), vault_meta.clone()], bunker::instruction::ProposeOwner { args: proposal }.data()),
            call(
                vec![bunker.clone(), vault_meta.clone()],
                bunker::instruction::CancelOwnerProposal { args: bunker::CancelOwnerProposalArgs { vault_index: 0 } }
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
                    vault_meta.clone(),
                    AccountMeta::new_readonly(new_vault, false),
                    AccountMeta::new(support::lookup_of(&new_vault), false),
                    AccountMeta::new(support::book_at(&new_vault), false),
                    AccountMeta::new_readonly(support::REGISTRY, false),
                    system,
                ],
                bunker::instruction::AddVault { args: bunker::AddVaultArgs { vault_index: 0, index: 1 } }.data(),
            ),
            self.set_config_authority(&vault_meta, Some(Keypair::new().pubkey())),
        ]
    }

    fn now(&self) -> u64 {
        u64::try_from(self.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp).unwrap_or_default()
    }

    fn set_config_authority(&self, authority: &AccountMeta, config_authority: Option<Address>) -> Instruction {
        let args = bunker::SetConfigAuthorityArgs { vault_index: 0, config_authority };

        Instruction {
            program_id: bunker::ID,
            accounts: vec![AccountMeta::new(self.bunker(), false), authority.clone()],
            data: bunker::instruction::SetConfigAuthority { args }.data(),
        }
    }

    /// Writes `key` as the bunker's config authority, as an earlier `set_config_authority` would.
    fn give_config_to(&mut self, key: &Address) -> Tested {
        let mut account = self.svm.get_account(&self.bunker()).ok_or("no bunker")?;
        let at = 8 + BUNKER_CONFIG_AUTHORITY_OFFSET;
        account.data.get_mut(at..at + 32).ok_or("short bunker")?.copy_from_slice(key.as_ref());

        self.svm.set_account(self.bunker(), account).map_err(debug)
    }

    fn config_authority(&self) -> Tested<ConfigAuthority> {
        let data = self.svm.get_account(&self.bunker()).ok_or("no bunker")?.data;

        Ok(BunkerAccount::parse(&data).map_err(debug)?.config_authority())
    }

    /// Sends `instruction` with the relayer and `signers`.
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

fn refused_with(refused: Result<(), String>, code: u32) -> bool {
    refused.is_err_and(|error| error.contains(&format!("Custom({code})")))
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

/// A key that signs in the vault's place is not the vault's PDA, so the authority check refuses it.
#[test]
fn an_admin_call_that_another_key_signs_is_refused() -> Tested {
    let mut opened = Opened::new()?;
    let impostor = Keypair::new();
    opened.svm.airdrop(&impostor.pubkey(), SOL).map_err(debug)?;
    let before = opened.svm.get_account(&opened.bunker()).ok_or("no bunker")?.data;

    for call in opened.admin_calls(&impostor.pubkey(), true) {
        let refused = opened.send(call.clone(), &[&impostor]);
        assert!(refused_with(refused, WRONG_AUTHORITY), "{:?}", call.data.get(..8));
    }

    assert_eq!(opened.svm.get_account(&opened.bunker()).ok_or("no bunker")?.data, before);

    Ok(())
}

/// The config authority signs each admin instruction directly and pays its rent. The last call hands
/// the config to a new key, and the old key is then refused.
#[test]
fn the_config_authority_calls_each_admin_instruction_directly() -> Tested {
    let mut opened = Opened::new()?;
    let cold = Keypair::new();
    opened.svm.airdrop(&cold.pubkey(), SOL).map_err(debug)?;
    opened.give_config_to(&cold.pubkey())?;

    let calls = opened.admin_calls(&cold.pubkey(), true);
    let Some(handover) = calls.last() else { return Err("no calls".to_owned()) };
    let next = handover.data.get(8 + 1 + 1..).ok_or("short data")?.to_vec();
    for call in calls.clone() {
        opened.send(call.clone(), &[&cold]).map_err(|error| format!("{:?}: {error}", call.data.get(..8)))?;
    }

    let next = ConfigAuthority::Key(sdp_intents_spec::Address(next.try_into().map_err(debug)?));
    assert_eq!(opened.config_authority()?, next);
    let stale = opened.admin_calls(&cold.pubkey(), true).into_iter().nth(2).ok_or("no configure")?;
    assert!(refused_with(opened.send(stale, &[&cold]), WRONG_AUTHORITY));

    Ok(())
}

/// The config authority clears itself, and then the vault's signature is needed again. The zero
/// address and an unchanged authority are refused.
#[test]
fn set_config_authority_clears_and_refuses_no_change() -> Tested {
    let mut opened = Opened::new()?;
    let cold = Keypair::new();
    opened.svm.airdrop(&cold.pubkey(), SOL).map_err(debug)?;
    opened.give_config_to(&cold.pubkey())?;
    let cold_meta = AccountMeta::new(cold.pubkey(), true);

    let zero = opened.set_config_authority(&cold_meta, Some(Address::new_from_array([0; 32])));
    assert!(refused_with(opened.send(zero, &[&cold]), BAD_DATA));
    let same = opened.set_config_authority(&cold_meta, Some(cold.pubkey()));
    assert!(refused_with(opened.send(same, &[&cold]), NO_SETTINGS_CHANGE));

    opened.send(opened.set_config_authority(&cold_meta, None), &[&cold])?;
    assert_eq!(opened.config_authority()?, ConfigAuthority::Owner);
    let again = opened.set_config_authority(&cold_meta, Some(cold.pubkey()));
    assert!(refused_with(opened.send(again, &[&cold]), WRONG_AUTHORITY));

    Ok(())
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Each admin recipe reads the bunker and the vault's index from the signing vault's
/// `WalletLookupV1`, and reads nothing else. Each read names a field by its offset after the
/// discriminator, so the layouts and the definitions change together.
#[test]
fn the_admin_recipes_read_the_fields_of_the_lookup_and_the_bunker() {
    use sdp_intents_bunker_text::BUNKER_SEED;

    const DEFINITIONS: [&str; 7] = [
        include_str!("../../../definitions/bunker/implementations/bunker/owner/propose.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/owner/cancelProposal.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/settings/configure.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/scope/widen.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/scope/narrow.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/vault/add.json"),
        include_str!("../../../definitions/bunker/implementations/bunker/configAuthority/set.json"),
    ];
    const LOOKUP_BUNKER: usize = 8 + core::mem::offset_of!(bunker::WalletLookupV1, bunker);
    const LOOKUP_INDEX: usize = 8 + core::mem::offset_of!(bunker::WalletLookupV1, vault_index);
    let (lookup_bunker, lookup_index) = (LOOKUP_BUNKER, LOOKUP_INDEX);
    let read = |account: &str, offset: usize| {
        format!(r#""account": "{{accounts.{account}}}", "owner": "{}", "offset": "{offset}""#, bunker::ID)
    };

    assert_eq!([lookup_bunker, lookup_index], [9, 41]);
    assert_eq!(BUNKER_SEED, b"bunker");
    for definition in DEFINITIONS {
        let reads = definition.matches(r#""read": {"#).count();
        let lookup_reads =
            [lookup_bunker, lookup_index].map(|offset| definition.matches(&read("lookup", offset)).count());

        assert_eq!(lookup_reads, [1, 1], "{definition}");
        assert_eq!(reads, 2, "{definition}");
    }
}

/// Each admin recipe calls the instruction by its Anchor discriminator.
#[test]
fn the_admin_recipes_name_the_instruction_discriminators() {
    use anchor_lang::Discriminator;

    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let pairs = [
        (
            include_str!("../../../definitions/bunker/implementations/bunker/owner/propose.json"),
            bunker::instruction::ProposeOwner::DISCRIMINATOR,
        ),
        (
            include_str!("../../../definitions/bunker/implementations/bunker/owner/cancelProposal.json"),
            bunker::instruction::CancelOwnerProposal::DISCRIMINATOR,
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
        (
            include_str!("../../../definitions/bunker/implementations/bunker/configAuthority/set.json"),
            bunker::instruction::SetConfigAuthority::DISCRIMINATOR,
        ),
    ];

    for (definition, discriminator) in pairs {
        let segment = format!(r#"{{ "value": "{}", "encoding": "hex" }}"#, hex(discriminator));
        assert!(definition.contains(&segment), "{segment} in {definition}");
    }
}
