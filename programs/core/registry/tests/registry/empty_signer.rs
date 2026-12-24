//! `execute` with a signer that holds no lamports. A sponsored wallet, or a wallet that an earlier
//! step emptied, looks like a new account. Only an input that the interface declares `new` is one.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{AccountMeta, Instruction};
use intents_spec::AccountRole;
use registry::RegistryError;

use crate::client::system_program;
use crate::execute::{enforce, execute_bundle, BundleTerms, TestStep, Transfer};
use crate::intents::{publish_intent, spec_address, system_transfer};
use crate::squads::new_account::{ACCOUNT_CREATE, LAMPORTS, OWNER, SYSTEM_ACCOUNT_CREATE};
use crate::svm::{failure, funded, lamports, send_plan, svm, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount, TOKEN_PROGRAM};
use crate::vector::own_scope;

const TOKENS: u64 = 500;

/// A transfer whose instructions the step supplies, by the System and the token program.
const SUPPLIED_TRANSFER: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/remote-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to} by an endpoint; memo {inputs.memo}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111", "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"] }
  ]
}"#;

fn empty(svm: &mut LiteSVM, wallet: &Address) -> Result<(), Failure> {
    svm.set_account(*wallet, Default::default()).map_err(|error| failure(format!("{error:?}")))
}

fn assign(wallet: &Address, program: &Address) -> Instruction {
    const ASSIGN: u32 = 1;

    Instruction {
        program: spec_address(&system_program()),
        accounts: vec![AccountMeta { address: spec_address(wallet), role: AccountRole::WritableSigner }],
        data: [&ASSIGN.to_le_bytes()[..], program.as_ref()].concat(),
    }
}

/// A mint, and a token account of it for each of two holders. The first holds [`TOKENS`].
struct Holdings {
    mint: Address,
    source: Address,
    destination: Address,
}

impl Holdings {
    fn set(svm: &mut LiteSVM, holder: &Address, receiver: &Address) -> Result<Self, Failure> {
        let mint = Address::new_unique();
        let source = associated_token_account(holder, &mint);
        let destination = associated_token_account(receiver, &mint);
        set_mint(svm, &mint, 0)?;
        set_token_account(svm, &source, &mint, holder, TOKENS)?;
        set_token_account(svm, &destination, &mint, receiver, 0)?;

        Ok(Self { mint, source, destination })
    }

    fn transfer(&self, holder: &Address, amount: u64) -> Instruction {
        const TRANSFER: u8 = 3;

        Instruction {
            program: spec_address(&TOKEN_PROGRAM),
            accounts: vec![
                AccountMeta { address: spec_address(&self.source), role: AccountRole::Writable },
                AccountMeta { address: spec_address(&self.destination), role: AccountRole::Writable },
                AccountMeta { address: spec_address(holder), role: AccountRole::ReadonlySigner },
            ],
            data: [&[TRANSFER][..], &amount.to_le_bytes()].concat(),
        }
    }
}

/// A step that sends `amount` of the holdings from the sender, then runs `after`.
fn token_step(setup: &Transfer, held: &Holdings, amount: u64, after: Vec<Instruction>) -> Result<TestStep, Failure> {
    let text = setup.intent("remote-transfer", &held.mint, amount);
    let calls = [vec![held.transfer(&setup.from.pubkey(), amount)], after].concat();

    setup.supplied_step(&text, calls, true)
}

/// The transfer meets every postcondition, and the build then gives the sender to a program.
#[test]
fn a_build_cannot_assign_a_sender_that_holds_no_lamports() {
    let mut setup = Transfer::new(SUPPLIED_TRANSFER).unwrap();
    let from = setup.from.pubkey();
    let held = Holdings::set(&mut setup.svm, &from, &setup.to.pubkey()).unwrap();
    empty(&mut setup.svm, &from).unwrap();

    let step = token_step(&setup, &held, 100, vec![assign(&from, &OWNER)]).unwrap();
    let failed = setup.send(&setup.bundle(&[step]).unwrap()).unwrap_err();
    assert!(failed.is(RegistryError::PostconditionFailed), "{failed}");

    let step = token_step(&setup, &held, 100, Vec::new()).unwrap();
    setup.send(&setup.bundle(&[step]).unwrap()).unwrap();
    assert_eq!(token_amount(&setup.svm, &held.destination), Some(100));
}

/// The first step sends every lamport of the sender, so the second step finds an empty wallet.
#[test]
fn a_build_cannot_assign_a_sender_that_an_earlier_step_emptied() {
    let mut setup = Transfer::new(SUPPLIED_TRANSFER).unwrap();
    let from = setup.from.pubkey();
    let held = Holdings::set(&mut setup.svm, &from, &setup.to.pubkey()).unwrap();
    let all = lamports(&setup.svm, &from);
    let text = setup.intent("remote-transfer", &system_program(), all);
    let emptying = || setup.supplied_step(&text, vec![system_transfer(&from, &setup.to.pubkey(), all)], true).unwrap();
    let assigning = token_step(&setup, &held, 100, vec![assign(&from, &OWNER)]).unwrap();
    let honest = token_step(&setup, &held, 100, Vec::new()).unwrap();
    let attack = setup.bundle(&[emptying(), assigning]).unwrap();
    let control = setup.bundle(&[emptying(), honest]).unwrap();

    let failed = setup.send(&attack).unwrap_err();
    assert!(failed.is(RegistryError::PostconditionFailed), "{failed}");

    setup.send(&control).unwrap();
    assert_eq!(lamports(&setup.svm, &from), 0);
}

/// Each wallet signs the transaction, and the step names neither as a signer. So no guard keeps its
/// tokens, and the build may not use its signature, whatever its balance.
#[test]
fn a_build_cannot_spend_the_tokens_of_a_wallet_that_the_step_does_not_name() {
    for (balance, declared) in [(SOL, false), (0, false), (0, true)] {
        let mut setup = Transfer::new(SUPPLIED_TRANSFER).unwrap();
        let wallet = Keypair::new();
        let thief = Address::new_unique();
        let held = Holdings::set(&mut setup.svm, &wallet.pubkey(), &thief).unwrap();
        if balance > 0 {
            setup.svm.airdrop(&wallet.pubkey(), balance).unwrap();
        }

        let text = setup.intent("remote-transfer", &system_program(), SOL);
        let honest = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
        let theft = held.transfer(&wallet.pubkey(), TOKENS);
        let step = setup.supplied_step(&text, vec![honest, theft], true).unwrap();
        let terms = BundleTerms { principal: declared.then(|| wallet.pubkey()), ..BundleTerms::default() };
        let wallets = [setup.from.pubkey(), wallet.pubkey()];
        let bundle = execute_bundle(&setup.svm, &setup.fee_payer.pubkey(), &[step], &wallets, &terms).unwrap();
        let sent = send_plan(&mut setup.svm, &bundle, &[&setup.fee_payer, &setup.from, &wallet]);

        assert_eq!(token_amount(&setup.svm, &held.destination), Some(0), "{balance} {declared}");
        let failed = sent.unwrap_err();
        assert!(failed.is(RegistryError::UnexpectedSigner), "{balance} {declared}: {failed}");
    }
}

/// The scope permits only another organization, so it refuses the step at each balance of the wallet.
#[test]
fn an_enforced_scope_binds_a_wallet_that_holds_no_lamports() {
    for emptied in [false, true] {
        for declared in [false, true] {
            let mut setup = Transfer::new(SUPPLIED_TRANSFER).unwrap();
            let from = setup.from.pubkey();
            let held = Holdings::set(&mut setup.svm, &from, &setup.to.pubkey()).unwrap();
            own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
            own_scope::create(&mut setup.svm, &setup.fee_payer, &from).unwrap();
            enforce(&mut setup.svm, &setup.from).unwrap();
            if emptied {
                empty(&mut setup.svm, &from).unwrap();
            }

            let step = token_step(&setup, &held, 100, Vec::new()).unwrap();
            let terms = BundleTerms { principal: declared.then_some(from), ..BundleTerms::default() };
            let failed = setup.send(&setup.bundle_with(&[step], &terms).unwrap()).unwrap_err();

            assert!(failed.is(RegistryError::OutOfScope), "{emptied} {declared}: {failed}");
        }
    }
}

/// The declared principal pays the rent, and its scope still binds the step.
#[test]
fn an_enforced_scope_binds_a_principal_that_pays_the_rent() {
    let mut setup = Transfer::new(SUPPLIED_TRANSFER).unwrap();
    let from = setup.from.pubkey();
    let held = Holdings::set(&mut setup.svm, &from, &setup.to.pubkey()).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &from).unwrap();
    enforce(&mut setup.svm, &setup.from).unwrap();

    let step = token_step(&setup, &held, 100, Vec::new()).unwrap();
    let terms = BundleTerms { principal: Some(from), ..BundleTerms::default() };
    let mut bundle = setup.bundle_with(&[step], &terms).unwrap();
    let [execute] = &mut bundle.transaction.instructions[..] else { panic!("one execute") };
    execute.accounts[1] = AccountMeta { address: spec_address(&from), role: AccountRole::WritableSigner };

    let failed = setup.send(&bundle).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
}

/// `account.create` of `account`.
struct Creation<'c> {
    account: &'c Keypair,
    payer: &'c Keypair,
    lamports: u64,
    principal: Option<Address>,
}

fn creation_setup() -> Result<Transfer, Failure> {
    let mut svm = svm()?;
    let interface = ACCOUNT_CREATE
        .replace(r#"[{ "name": "sol", "type": "mint" }]"#, "[]")
        .replace("{outputs.sol}", "11111111111111111111111111111111");
    let implementation = SYSTEM_ACCOUNT_CREATE.replace(",\n    \"outputs\": { \"sol\": \"systemProgram\" }", "");
    let published = publish_intent(&mut svm, interface.leak(), implementation.leak(), true)?;
    let fee_payer = funded(&mut svm, SOL)?;
    let from = funded(&mut svm, SOL)?;

    Ok(Transfer { svm, published, fee_payer, from, to: Keypair::new() })
}

fn create(setup: &mut Transfer, creation: &Creation<'_>) -> Result<(), Failure> {
    let (payer, account) = (creation.payer.pubkey(), creation.account.pubkey());
    let text = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/account.create@^1",
             "implementation": "chewing.glass/system.account.create@^1",
             "inputs": {{ "payer": "{payer}", "account": "{account}", "lamports": "{}", "owner": "{OWNER}" }} }}"#,
        creation.lamports
    );
    let signing = |address: &Address| AccountMeta { address: spec_address(address), role: AccountRole::WritableSigner };
    let funding = system_transfer(&payer, &account, creation.lamports);
    let funding = Instruction { accounts: vec![signing(&payer), signing(&account)], ..funding };
    let step = setup.supplied_step(&text, vec![funding, assign(&account, &OWNER)], false)?;
    let terms = BundleTerms { principal: creation.principal, ..BundleTerms::default() };
    let bundle =
        execute_bundle(&setup.svm, &setup.fee_payer.pubkey(), &[step], &[payer, account, setup.from.pubkey()], &terms)?;
    let signers: &[&Keypair] = match payer == account {
        true => &[&setup.fee_payer, creation.account],
        false => &[&setup.fee_payer, creation.payer, creation.account],
    };

    send_plan(&mut setup.svm, &bundle, signers).map(drop)
}

/// An input that the interface declares `new` takes a System account with no data. The wallet that
/// the bundle declares, or that the step also names as an authority, is never a new account. An
/// address that holds lamports is one, because anyone can send lamports to an address.
#[test]
fn a_new_input_never_takes_the_address_of_a_wallet() {
    let mut setup = creation_setup().unwrap();
    let payer = setup.from.insecure_clone();
    let refuses = |setup: &mut Transfer, creation: Creation<'_>| {
        let failed = create(setup, &creation).unwrap_err();
        assert!(failed.is(RegistryError::NotNewAccount), "{failed}");
        assert_ne!(setup.svm.get_account(&creation.account.pubkey()).map(|account| account.owner), Some(OWNER));
    };

    let account = Keypair::new();
    let principal = Some(account.pubkey());
    refuses(&mut setup, Creation { account: &account, payer: &payer, lamports: LAMPORTS, principal });
    refuses(&mut setup, Creation { account: &account, payer: &account, lamports: 0, principal: None });

    create(&mut setup, &Creation { account: &account, payer: &payer, lamports: LAMPORTS, principal: None }).unwrap();
    assert_eq!(setup.svm.get_account(&account.pubkey()).map(|account| account.owner), Some(OWNER));

    let held = funded(&mut setup.svm, SOL).unwrap();
    create(&mut setup, &Creation { account: &held, payer: &payer, lamports: LAMPORTS, principal: None }).unwrap();
    assert_eq!(setup.svm.get_account(&held.pubkey()).map(|account| account.owner), Some(OWNER));
}
