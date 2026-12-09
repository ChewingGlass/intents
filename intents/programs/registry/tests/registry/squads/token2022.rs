//! A Squads vault sends a Token-2022 mint through `chewing.glass/token2022.transfer` and
//! `token-2022-builder`. The proposal stores the build. When the transaction runs, the registry builds
//! the intent again, and a build that changed makes the execution fail.

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_planner::AccountMeta;
use sdp_intents_spec::AccountRole;

use super::checked::{execute_directly, failed_in, Compact};
use super::*;
use crate::svm::{lamports, send_plan};
use crate::token::token_amount;

const TOKEN_2022_BUILDER: &[u8] = include_bytes!("../../../../target/deploy/token_2022_builder.so");
const TOKEN_2022_BUILDER_PROGRAM: Address = Address::from_str_const("Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp");
const HOOK: &[u8] = include_bytes!("../../../../target/deploy/test_transfer_hook.so");
const HOOK_PROGRAM: Address = Address::from_str_const("9dRuqr7dtKTnPJacira1fasr8q7HddDhPfzf2jGAuvQv");
const TOKEN_2022: Address = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const ASSOCIATED_TOKEN: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const SYSTEM: Address = Address::from_str_const("11111111111111111111111111111111");
const TRANSFER_HOOK: u16 = 14;
const METADATA_POINTER: u16 = 18;
const TOKEN_METADATA: u16 = 19;
const ACCOUNT_TYPE_MINT: u8 = 1;
/// The length of a token account, which a mint with extensions pads to before its account type.
const BASE_ACCOUNT_LEN: usize = 165;
/// The first 8 bytes of SHA-256 of `spl-transfer-hook-interface:execute`.
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];
const MINT_TO: u8 = 7;
const CREATE_IDEMPOTENT: u8 = 1;
const FUNDED: u64 = 1_000_000;
const AMOUNT: u64 = 250_000;
/// A Token-2022 associated token account holds the immutable owner extension, so it is 170 bytes.
const ATA_LEN: usize = 170;
/// `SystemError::ResultWithNegativeLamports`: the payer of a transfer or an account creation holds
/// too few lamports.
const RESULT_WITH_NEGATIVE_LAMPORTS: u32 = 1;

/// The mint's extensions: a metadata pointer and token metadata, or a transfer hook of the test
/// hook program.
#[derive(Clone, Copy)]
enum Extensions {
    Metadata,
    Hook,
}

struct Token2022 {
    setup: Setup,
    member: Keypair,
    mint: Address,
}

/// A multisig whose vault holds [`FUNDED`] of a mint with `extensions`.
fn token2022_setup(extensions: Extensions) -> Result<Token2022, Failure> {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS)?;
    let debug = |error: &dyn core::fmt::Debug| failure(format!("{error:?}"));
    setup.svm.add_program(TOKEN_2022_BUILDER_PROGRAM, TOKEN_2022_BUILDER).map_err(|error| debug(&error))?;
    setup.svm.add_program(HOOK_PROGRAM, HOOK).map_err(|error| debug(&error))?;

    let authority = funded(&mut setup.svm, SOL)?;
    let mint = Address::new_unique();
    let data = mint_data(&mint, &authority.pubkey(), extensions)?;
    set_account(&mut setup, mint, TOKEN_2022, data)?;

    if let Extensions::Hook = extensions {
        set_meta_list(&mut setup, &mint, &Address::new_unique())?;
    }

    let vault = setup.vault;
    let source = ata(&vault, &mint);
    let create = create_ata(&authority.pubkey(), &vault, &mint);
    send(&mut setup.svm, &authority, &[create, mint_to(&mint, &source, &authority.pubkey(), FUNDED)], &[&authority])?;

    Ok(Token2022 { setup, member, mint })
}

fn set_account(setup: &mut Setup, address: Address, owner: Address, data: Vec<u8>) -> Result<(), Failure> {
    let lamports = setup.svm.minimum_balance_for_rent_exemption(data.len());
    let account = solana_account::Account { lamports, data, owner, executable: false, rent_epoch: 0 };

    setup.svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))
}

/// A mint of 6 decimals whose mint authority is `authority`, then its account type and its TLV
/// entries.
fn mint_data(mint: &Address, authority: &Address, extensions: Extensions) -> Result<Vec<u8>, Failure> {
    let some = 1u32.to_le_bytes();
    let base = [&some[..], authority.as_ref(), &FUNDED.to_le_bytes(), &[6, 1], &[0; 36]].concat();
    let padding = vec![0; BASE_ACCOUNT_LEN.saturating_sub(base.len())];
    let entries = match extensions {
        Extensions::Metadata => {
            let pointer = [&[0; 32][..], mint.as_ref()].concat();
            let texts = [borsh_text("Bunker")?, borsh_text("BNKR")?, borsh_text("")?].concat();
            let metadata = [authority.as_ref(), mint.as_ref(), &texts, &0u32.to_le_bytes()].concat();

            [tlv(METADATA_POINTER, &pointer)?, tlv(TOKEN_METADATA, &metadata)?].concat()
        }
        Extensions::Hook => tlv(TRANSFER_HOOK, &[authority.as_ref(), HOOK_PROGRAM.as_ref()].concat())?,
    };

    Ok([base, padding, vec![ACCOUNT_TYPE_MINT], entries].concat())
}

fn borsh_text(text: &str) -> Result<Vec<u8>, Failure> {
    let len = u32::try_from(text.len()).map_err(|error| failure(error.to_string()))?;

    Ok([&len.to_le_bytes()[..], text.as_bytes()].concat())
}

fn tlv(kind: u16, value: &[u8]) -> Result<Vec<u8>, Failure> {
    let len = u16::try_from(value.len()).map_err(|error| failure(error.to_string()))?;

    Ok([&kind.to_le_bytes()[..], &len.to_le_bytes(), value].concat())
}

/// The hook's extra account meta list for `mint`, as the hook's authority writes it: one readonly
/// account at the fixed address `extra`.
fn set_meta_list(setup: &mut Setup, mint: &Address, extra: &Address) -> Result<(), Failure> {
    let (meta_list, _) = Address::find_program_address(&[b"extra-account-metas", mint.as_ref()], &HOOK_PROGRAM);
    let fixed_meta = [&[0][..], extra.as_ref(), &[0, 0]].concat();
    let list = [&1u32.to_le_bytes()[..], &fixed_meta].concat();
    let list_len = u32::try_from(list.len()).map_err(|error| failure(error.to_string()))?;

    set_account(setup, meta_list, HOOK_PROGRAM, [&EXECUTE_DISCRIMINATOR[..], &list_len.to_le_bytes(), &list].concat())
}

fn ata(owner: &Address, mint: &Address) -> Address {
    Address::find_program_address(&[owner.as_ref(), TOKEN_2022.as_ref(), mint.as_ref()], &ASSOCIATED_TOKEN).0
}

fn meta(address: &Address, role: AccountRole) -> AccountMeta {
    AccountMeta { address: spec_address(address), role }
}

fn create_ata(payer: &Address, owner: &Address, mint: &Address) -> Instruction {
    Instruction {
        program: spec_address(&ASSOCIATED_TOKEN),
        accounts: vec![
            meta(payer, AccountRole::WritableSigner),
            meta(&ata(owner, mint), AccountRole::Writable),
            meta(owner, AccountRole::Readonly),
            meta(mint, AccountRole::Readonly),
            meta(&SYSTEM, AccountRole::Readonly),
            meta(&TOKEN_2022, AccountRole::Readonly),
        ],
        data: vec![CREATE_IDEMPOTENT],
    }
}

fn mint_to(mint: &Address, account: &Address, authority: &Address, amount: u64) -> Instruction {
    Instruction {
        program: spec_address(&TOKEN_2022),
        accounts: vec![
            meta(mint, AccountRole::Writable),
            meta(account, AccountRole::Writable),
            meta(authority, AccountRole::ReadonlySigner),
        ],
        data: [&[MINT_TO][..], &amount.to_le_bytes()].concat(),
    }
}

impl Token2022 {
    fn inputs(&self) -> String {
        format!(
            r#"{{ "from": "{}", "to": "{}", "mint": "{}", "amount": "{AMOUNT}" }}"#,
            self.setup.vault, self.setup.to, self.mint,
        )
    }

    /// The member proposes the send. The vault funds the recipient's new token account, so the
    /// proposal's rent cap covers its rent.
    fn propose(&mut self) -> Result<Plan, Failure> {
        let transaction = stated_text("token.transfer", "token2022.transfer", &self.inputs());
        let mut catalog = catalog(&self.setup.organization);
        catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
        catalog.compile_implementation(definitions::TOKEN_2022_TRANSFER).map_err(report)?;
        let rent_cap = Some(self.setup.svm.minimum_balance_for_rent_exemption(ATA_LEN));
        let options = ProposalOptions { rent_cap, ..ProposalOptions::default() };
        let plan = propose(&self.setup, catalog, &transaction, &self.member.pubkey(), &[], &options)?;
        send_plan(&mut self.setup.svm, &plan, &[&self.member])?;

        Ok(plan)
    }

    /// `vote` on the proposal, with the send as its witness.
    fn vote(&mut self, vote: Vote) -> Result<(), Failure> {
        let documents = vote_documents(&self.setup, vote, NEXT_INDEX, &self.member.pubkey())?;
        let intent = crate::intents::intent_text("token.transfer", "token2022.transfer", &self.inputs());
        let witness = compile(
            &self.setup.organization,
            definitions::TOKEN_TRANSFER,
            definitions::TOKEN_2022_TRANSFER,
            &intent,
            &self.setup.vault,
        )?;
        let plan =
            prepare_for_voter(&self.setup, &documents, &[witness.as_witness(spec_address(&self.setup.vault))], &[])?;

        send_plan(&mut self.setup.svm, &plan, &[&self.member]).map(drop)
    }

    /// Someone other than the recipient creates the recipient's token account.
    fn create_recipient_account(&mut self) -> Result<(), Failure> {
        let payer = funded(&mut self.setup.svm, SOL)?;
        let create = create_ata(&payer.pubkey(), &self.setup.to, &self.mint);

        send(&mut self.setup.svm, &payer, &[create], &[&payer])
    }

    fn balance(&self, owner: &Address) -> Option<u64> {
        token_amount(&self.setup.svm, &ata(owner, &self.mint))
    }
}

#[test]
fn a_vault_proposes_and_executes_a_token_2022_send() {
    let mut token = token2022_setup(Extensions::Metadata).unwrap();

    token.propose().unwrap();
    token.vote(Vote::Approve).unwrap();
    token.vote(Vote::Execute).unwrap();

    assert_eq!(token.balance(&token.setup.vault), Some(FUNDED - AMOUNT));
    assert_eq!(token.balance(&token.setup.to), Some(AMOUNT));
}

/// The build creates the recipient's token account idempotently whether or not it exists, so an
/// account that someone creates after the proposal leaves the build as it was.
#[test]
fn a_send_executes_after_someone_creates_the_recipients_account() {
    let mut token = token2022_setup(Extensions::Metadata).unwrap();
    token.propose().unwrap();
    token.vote(Vote::Approve).unwrap();

    token.create_recipient_account().unwrap();
    token.vote(Vote::Execute).unwrap();

    assert_eq!(token.balance(&token.setup.vault), Some(FUNDED - AMOUNT));
    assert_eq!(token.balance(&token.setup.to), Some(AMOUNT));
}

/// The hook's authority changes the extra account meta list after the proposal, so the build of the
/// intent names another account, and the stored check refuses.
#[test]
fn a_build_that_changed_after_the_proposal_fails_the_execution() {
    let mut token = token2022_setup(Extensions::Hook).unwrap();
    let proposal = token.propose().unwrap();
    token.vote(Vote::Approve).unwrap();

    let mint = token.mint;
    set_meta_list(&mut token.setup, &mint, &Address::new_unique()).unwrap();

    let message = Compact::of_plan(&proposal).unwrap();
    let member = token.member.insecure_clone();
    let failed = execute_directly(&mut token.setup, NEXT_INDEX, &message, &member).unwrap_err();

    assert!(failed.is(registry::RegistryError::WrongInstructionsHash) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(proposal_status(&token.setup, NEXT_INDEX), Some(APPROVED));
    assert_eq!(token.balance(&token.setup.vault), Some(FUNDED));
}

/// The stored check creates the guard snapshot from the vault's SOL, and `assert_intent` returns the
/// rent to the vault. So a token send from a vault that holds no SOL fails when it runs. The same
/// send from a vault that holds SOL leaves that SOL as it was.
#[test]
fn a_token_send_needs_sol_in_the_vault_only_while_it_runs() {
    let mut token = token2022_setup(Extensions::Metadata).unwrap();
    let proposal = token.propose().unwrap();
    token.vote(Vote::Approve).unwrap();
    token.create_recipient_account().unwrap();

    let vault = token.setup.vault;
    let empty = solana_account::Account { lamports: 0, data: vec![], owner: SYSTEM, executable: false, rent_epoch: 0 };
    token.setup.svm.set_account(vault, empty).unwrap();

    let message = Compact::of_plan(&proposal).unwrap();
    let member = token.member.insecure_clone();
    let failed = execute_directly(&mut token.setup, NEXT_INDEX, &message, &member).unwrap_err();

    assert_eq!(failed.custom_code(), Some(RESULT_WITH_NEGATIVE_LAMPORTS), "{failed}");
    assert!(failed_in(&failed, &SYSTEM) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(proposal_status(&token.setup, NEXT_INDEX), Some(APPROVED));
    assert_eq!(token.balance(&vault), Some(FUNDED));

    token.setup.svm.airdrop(&vault, SOL).unwrap();
    execute_directly(&mut token.setup, NEXT_INDEX, &message, &member).unwrap();

    assert_eq!(lamports(&token.setup.svm, &vault), SOL);
    assert_eq!(token.balance(&token.setup.to), Some(AMOUNT));
}
