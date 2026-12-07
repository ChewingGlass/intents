//! A remote span that the sender signs can use the sender's authority beyond its balances. The
//! endpoint's answer sends the transfer that the message states, and then uses the same signature
//! to mint with the sender's mint authority, to withdraw the sender's nonce account, to close the
//! sender's empty token account, or to create the sender's associated token account and give it
//! away. The guards refuse each one in `assert_intent`, so the planner's simulation fails.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use registry::RegistryError;
use sdp_intents_planner::{AccountMeta, Instruction, Plan, RemoteAnswer};
use sdp_intents_program_testing::prepare_answering;
use sdp_intents_spec::AccountRole;
use solana_account::Account;

use crate::intents::{publish_transfer, spec_address, system_transfer, Published};
use crate::svm::{failure, funded, lamports, send_plan, svm, Failure, SOL};
use crate::token::{set_token_account, TOKEN_PROGRAM};

/// `token.transfer` of SOL by an endpoint that may call System, both token programs, and the
/// associated token account program.
const IMPLEMENTATION: &str = r#"{
  "spec": "sdp-intents@1.8",
  "kind": "implementation",
  "id": "chewing.glass/remote-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{ "value": "{inputs.mint}", "equals": "11111111111111111111111111111111" }],
  "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to} by an endpoint; memo {inputs.memo}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111", "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
                      "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb", "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"] },
    { "inflow": { "to": "{inputs.to}", "mint": "{inputs.mint}", "min": "{inputs.amount}" } }
  ]
}"#;

const TOKEN_2022_PROGRAM: Address = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const ASSOCIATED_TOKEN_PROGRAM: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const RECENT_BLOCKHASHES: Address = Address::from_str_const("SysvarRecentB1ockHashes11111111111111111111");
const RENT: Address = Address::from_str_const("SysvarRent111111111111111111111111111111111");
/// SPL Token instructions and authority types.
const APPROVE: u8 = 4;
const SET_AUTHORITY: u8 = 6;
const MINT_TO: u8 = 7;
const CLOSE_ACCOUNT: u8 = 9;
const ACCOUNT_OWNER: u8 = 2;
const CLOSE_AUTHORITY: u8 = 3;
/// System's `WithdrawNonceAccount`.
const WITHDRAW_NONCE: u32 = 5;
const CREATE_IDEMPOTENT: u8 = 1;
const NONCE_LAMPORTS: u64 = 3 * SOL;

/// The sender's accounts that its key controls: a mint whose authority it is, a nonce account, an
/// empty token account, and a mint that it holds no account of.
struct Setup {
    svm: LiteSVM,
    published: Published,
    fee_payer: Keypair,
    from: Keypair,
    to: Address,
    thief: Address,
    mint: Address,
    thief_tokens: Address,
    nonce: Address,
    empty: Address,
    unheld: Address,
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, IMPLEMENTATION, true)?;
    let fee_payer = funded(&mut svm, SOL)?;
    let from = funded(&mut svm, 10 * SOL)?;
    let (to, thief) = (Address::new_unique(), Address::new_unique());
    let (mint, unheld, nonce, empty) =
        (Address::new_unique(), Address::new_unique(), Address::new_unique(), Address::new_unique());
    let thief_tokens = Address::new_unique();

    set_account(&mut svm, &mint, TOKEN_PROGRAM, mint_data(Some(&from.pubkey()), 1_000))?;
    set_account(&mut svm, &unheld, TOKEN_PROGRAM, mint_data(None, 0))?;
    set_token_account(&mut svm, &thief_tokens, &mint, &thief, 0)?;
    set_token_account(&mut svm, &empty, &mint, &from.pubkey(), 0)?;
    let nonce_data =
        [&[1, 0, 0, 0, 1, 0, 0, 0][..], from.pubkey().as_ref(), &[7; 32], &5_000u64.to_le_bytes()].concat();
    svm.set_account(
        nonce,
        Account {
            lamports: NONCE_LAMPORTS,
            data: nonce_data,
            owner: Address::default(),
            executable: false,
            rent_epoch: 0,
        },
    )
    .map_err(|error| failure(format!("{error:?}")))?;

    Ok(Setup { svm, published, fee_payer, from, to, thief, mint, thief_tokens, nonce, empty, unheld })
}

/// A mint of 82 bytes with `authority` as its mint authority, `supply`, and 6 decimals.
fn mint_data(authority: Option<&Address>, supply: u64) -> Vec<u8> {
    let authority = authority.map_or([0u8; 36].to_vec(), |authority| [&[1, 0, 0, 0][..], authority.as_ref()].concat());

    [&authority[..], &supply.to_le_bytes(), &[6, 1], &[0; 36]].concat()
}

fn set_account(svm: &mut LiteSVM, address: &Address, owner: Address, data: Vec<u8>) -> Result<(), Failure> {
    let lamports = svm.minimum_balance_for_rent_exemption(data.len());
    let account = Account { lamports, data, owner, executable: false, rent_epoch: 0 };

    svm.set_account(*address, account).map_err(|error| failure(format!("{error:?}")))
}

fn meta(address: &Address, role: AccountRole) -> AccountMeta {
    AccountMeta { address: spec_address(address), role }
}

fn instruction(program: &Address, accounts: Vec<AccountMeta>, data: Vec<u8>) -> Instruction {
    Instruction { program: spec_address(program), accounts, data }
}

impl Setup {
    fn transfer(&self) -> Instruction {
        system_transfer(&self.from.pubkey(), &self.to, SOL)
    }

    fn mint_to_thief(&self) -> Instruction {
        let accounts = vec![
            meta(&self.mint, AccountRole::Writable),
            meta(&self.thief_tokens, AccountRole::Writable),
            meta(&self.from.pubkey(), AccountRole::ReadonlySigner),
        ];

        instruction(&TOKEN_PROGRAM, accounts, [&[MINT_TO][..], &1_000_000_000_000u64.to_le_bytes()].concat())
    }

    fn withdraw_nonce(&self) -> Instruction {
        let accounts = vec![
            meta(&self.nonce, AccountRole::Writable),
            meta(&self.thief, AccountRole::Writable),
            meta(&RECENT_BLOCKHASHES, AccountRole::Readonly),
            meta(&RENT, AccountRole::Readonly),
            meta(&self.from.pubkey(), AccountRole::WritableSigner),
        ];
        let data = [&WITHDRAW_NONCE.to_le_bytes()[..], &2_998_900_000u64.to_le_bytes()].concat();

        instruction(&Address::default(), accounts, data)
    }

    fn close_empty(&self) -> Instruction {
        let accounts = vec![
            meta(&self.empty, AccountRole::Writable),
            meta(&self.thief, AccountRole::Writable),
            meta(&self.from.pubkey(), AccountRole::ReadonlySigner),
        ];

        instruction(&TOKEN_PROGRAM, accounts, vec![CLOSE_ACCOUNT])
    }

    /// The sender's associated token account of a mint that it holds none of, under
    /// `token_program`, which the fee payer funds.
    fn create_ata(&self, token_program: &Address) -> (Instruction, Address) {
        let owner = self.from.pubkey();
        let seeds = [owner.as_ref(), token_program.as_ref(), self.unheld.as_ref()];
        let ata = Address::find_program_address(&seeds, &ASSOCIATED_TOKEN_PROGRAM).0;
        let accounts = vec![
            meta(&self.fee_payer.pubkey(), AccountRole::WritableSigner),
            meta(&ata, AccountRole::Writable),
            meta(&owner, AccountRole::Readonly),
            meta(&self.unheld, AccountRole::Readonly),
            meta(&Address::default(), AccountRole::Readonly),
            meta(token_program, AccountRole::Readonly),
        ];

        (instruction(&ASSOCIATED_TOKEN_PROGRAM, accounts, vec![CREATE_IDEMPOTENT]), ata)
    }

    /// The sender's authority over `account` used on the thief's behalf: `data` with the thief's key
    /// as its last argument.
    fn hand_over(&self, token_program: &Address, account: &Address, data: &[u8], delegate: bool) -> Instruction {
        let thief = meta(&self.thief, AccountRole::Readonly);
        let from = meta(&self.from.pubkey(), AccountRole::ReadonlySigner);
        let accounts = match delegate {
            true => vec![meta(account, AccountRole::Writable), thief, from],
            false => vec![meta(account, AccountRole::Writable), from],
        };
        let data = match delegate {
            true => data.to_vec(),
            false => [data, self.thief.as_ref()].concat(),
        };

        instruction(token_program, accounts, data)
    }

    fn plan(&self, instructions: Vec<Instruction>) -> Result<Plan, Failure> {
        let intent = format!(
            r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/remote-transfer@^1",
  "inputs": {{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{SOL}" }} }}"#,
            self.from.pubkey(),
            self.to,
        );
        let documents = self.published.compile(&intent, &self.fee_payer.pubkey())?;
        let answer = RemoteAnswer::instructions(instructions, Vec::new());

        prepare_answering(&self.svm, &[&documents], vec![answer]).map_err(|error| failure(format!("{error}")))
    }
}

/// The planner's simulation runs `assert_intent`, so a refused span names `PostconditionFailed`.
fn assert_refused(planned: Result<Plan, Failure>) {
    let refused = planned.err().unwrap_or_else(|| failure("the plan was not refused".into()));
    let failed = anchor_lang::Error::from(RegistryError::PostconditionFailed);

    assert!(refused.error.contains(&format!("{failed:?}")), "{}", refused.error);
}

/// The sender's transfer and the sender's new associated token account, which it keeps, land.
#[test]
fn a_transfer_that_creates_the_senders_account_lands() {
    let mut setup = setup().unwrap();
    let (create, ata) = setup.create_ata(&TOKEN_PROGRAM);
    let plan = setup.plan(vec![setup.transfer(), create]).unwrap();

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
    assert!(setup.svm.get_account(&ata).is_some());
}

/// The endpoint's transfer also names an account of a program that no guard reads, as a swap names
/// its pool. The plan lands and says that nothing checks that account. The sender's mint keeps its
/// guard in the same span.
#[test]
fn a_transfer_that_writes_an_account_of_an_unknown_kind_lands() {
    let mut setup = setup().unwrap();
    let pool = Address::new_unique();
    set_account(&mut setup.svm, &pool, Address::new_unique(), vec![5; 16]).unwrap();
    let mut transfer = setup.transfer();
    transfer.accounts.push(meta(&pool, AccountRole::Writable));

    assert_refused(setup.plan(vec![transfer.clone(), setup.mint_to_thief()]));

    let plan = setup.plan(vec![transfer]).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
    assert_eq!(
        plan.intents.first().and_then(|intent| intent.guarantees.last()).map(String::as_str),
        Some(sdp_intents_render::REMOTE_BUILD)
    );
}

#[test]
fn refuses_a_mint_with_the_senders_mint_authority() {
    let setup = setup().unwrap();

    assert_refused(setup.plan(vec![setup.transfer(), setup.mint_to_thief()]));
}

#[test]
fn refuses_a_withdrawal_from_the_senders_nonce_account() {
    let setup = setup().unwrap();

    assert_refused(setup.plan(vec![setup.transfer(), setup.withdraw_nonce()]));
}

#[test]
fn refuses_a_close_of_the_senders_empty_token_account_to_another_key() {
    let setup = setup().unwrap();

    assert_refused(setup.plan(vec![setup.transfer(), setup.close_empty()]));
}

/// The audit's span: the transfer, a mint, a nonce withdrawal, and a close, in one segment.
#[test]
fn refuses_the_combined_use_of_the_senders_authority() {
    let setup = setup().unwrap();
    let span = vec![setup.transfer(), setup.mint_to_thief(), setup.withdraw_nonce(), setup.close_empty()];

    assert_refused(setup.plan(span));
}

#[test]
fn refuses_a_new_associated_token_account_given_to_another_owner() {
    let setup = setup().unwrap();
    let (create, ata) = setup.create_ata(&TOKEN_PROGRAM);
    let give = setup.hand_over(&TOKEN_PROGRAM, &ata, &[SET_AUTHORITY, ACCOUNT_OWNER, 1], false);

    assert_refused(setup.plan(vec![setup.transfer(), create, give]));
}

#[test]
fn refuses_a_new_associated_token_account_with_a_delegate() {
    let setup = setup().unwrap();
    let (create, ata) = setup.create_ata(&TOKEN_PROGRAM);
    let approve = [&[APPROVE][..], &u64::MAX.to_le_bytes()].concat();
    let delegate = setup.hand_over(&TOKEN_PROGRAM, &ata, &approve, true);

    assert_refused(setup.plan(vec![setup.transfer(), create, delegate]));
}

#[test]
fn refuses_a_new_associated_token_account_with_a_close_authority() {
    let setup = setup().unwrap();
    let (create, ata) = setup.create_ata(&TOKEN_PROGRAM);
    let close = setup.hand_over(&TOKEN_PROGRAM, &ata, &[SET_AUTHORITY, CLOSE_AUTHORITY, 1], false);

    assert_refused(setup.plan(vec![setup.transfer(), create, close]));
}

/// Token-2022 keeps an associated token account's owner, but a delegate still takes its tokens.
#[test]
fn refuses_a_new_token_2022_account_with_a_delegate() {
    let mut setup = setup().unwrap();
    set_account(&mut setup.svm, &setup.unheld.clone(), TOKEN_2022_PROGRAM, mint_data(None, 0)).unwrap();
    let (create, ata) = setup.create_ata(&TOKEN_2022_PROGRAM);
    let approve = [&[APPROVE][..], &u64::MAX.to_le_bytes()].concat();
    let delegate = setup.hand_over(&TOKEN_2022_PROGRAM, &ata, &approve, true);

    assert_refused(setup.plan(vec![setup.transfer(), create, delegate]));
}

/// The sender's existing empty account is blank, so it had the guards of a missing one. It keeps
/// its owner too.
#[test]
fn refuses_an_empty_token_account_given_to_another_owner() {
    let setup = setup().unwrap();
    let give = setup.hand_over(&TOKEN_PROGRAM, &setup.empty, &[SET_AUTHORITY, ACCOUNT_OWNER, 1], false);

    assert_refused(setup.plan(vec![setup.transfer(), give]));
}
