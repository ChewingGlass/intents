use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_compiler::Catalog;
use intents_planner::Plan;
use intents_program_testing::{prepare, Documents};
use registry::RegistryError;
use solana_account::Account;

use crate::fixture::{Named, Organization};
use crate::intents::{catalog, report};
use crate::svm::{failure, funded, send_plan, svm, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};

const EXACT: &str = include_str!("../../../../../definitions/solana.org/compiled/interfaces/token/payment.json");
const NET: &str = include_str!("../../../../../definitions/solana.org/compiled/interfaces/token/netPayment.json");
const ALL: &str = include_str!("../../../../../definitions/solana.org/compiled/interfaces/token/paymentAll.json");
const EXACT_SOL: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/system/token/payment.json");
const EXACT_SPL: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/splToken/payment.json");
const ALL_SPL: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/splToken/paymentAll.json");
const TOKEN_2022_NET: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/token2022/netPayment.json");
const TOKEN_2022_ALL: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/token2022/paymentAll.json");
const BUILDER: &[u8] = include_bytes!("../../../../target/deploy/token_2022_builder.so");

const BUILDER_PROGRAM: Address = Address::from_str_const("Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp");
const TOKEN_2022: Address = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const ASSOCIATED_TOKEN: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

const GROSS: u64 = 250_000;
const MIN_RECEIPT: u64 = 247_500;
const FUNDING: u64 = 1_000_000;
const MAXIMUM_FEE: u64 = 10_000;
const FULL_BALANCE_RECEIPT: u64 = FUNDING - MAXIMUM_FEE;
const TRANSFER_FEE_CONFIG: u16 = 1;
const TRANSFER_FEE_AMOUNT: u16 = 2;

enum PaymentRequest {
    Exact { amount: u64 },
    Net { gross: u64, minimum: u64 },
    FullBalance { minimum: u64 },
}

impl PaymentRequest {
    fn amounts(&self) -> String {
        match self {
            Self::Exact { amount } => format!(r#""amount": "{amount}""#),
            Self::Net { gross, minimum } => format!(r#""amount": "{gross}", "minReceived": "{minimum}""#),
            Self::FullBalance { minimum } => format!(r#""minReceived": "{minimum}""#),
        }
    }
}

struct Setup {
    svm: LiteSVM,
    catalog: Catalog,
    fee_payer: Keypair,
    sender: Keypair,
    recipient: Address,
    interface: String,
    implementation: String,
}

impl Setup {
    fn new(interface: &str, implementation: &str) -> Result<Self, Failure> {
        let mut svm = svm()?;
        let organization = Organization::create(&mut svm, "solana.org")?;
        let mut catalog = catalog(&organization);
        let interface = catalog.compile_interface(interface).map_err(report)?.clone();
        let implementation = catalog.compile_implementation(implementation).map_err(report)?.clone();
        let interface_doc = Named { name: &interface.id.name, document: &interface.bytes };
        let implementation_doc = Named { name: &implementation.id.name, document: &implementation.bytes };
        organization.publish_approved(&mut svm, &interface_doc, &implementation_doc)?;

        let fee_payer = funded(&mut svm, SOL)?;
        let sender = funded(&mut svm, 10 * SOL)?;
        let recipient = Keypair::new().pubkey();

        Ok(Self {
            svm,
            catalog,
            fee_payer,
            sender,
            recipient,
            interface: interface.id.name,
            implementation: implementation.id.name,
        })
    }

    fn plan(&self, mint: Address, payment: PaymentRequest) -> Result<Plan, Failure> {
        let amounts = payment.amounts();
        let intent = format!(
            r#"{{ "spec": "intents@1", "kind": "intent",
                 "interface": "solana.org/{}@1.0.0", "implementation": "solana.org/{}@^1",
                 "inputs": {{ "from": "{}", "to": "{}", "mint": "{mint}", {amounts} }}
               }}"#,
            self.interface,
            self.implementation,
            self.sender.pubkey(),
            self.recipient,
        );
        let intent = self.catalog.compile_intent(&intent).map_err(report)?;
        let documents = Documents::from_compiled(intent, &self.fee_payer.pubkey());

        prepare(&self.svm, &documents).map_err(|error| failure(format!("{error:?}")))
    }

    fn net_payment() -> Result<Self, Failure> {
        let mut setup = Self::new(NET, TOKEN_2022_NET)?;
        setup.svm.add_program(BUILDER_PROGRAM, BUILDER).map_err(|error| failure(format!("{error:?}")))?;

        Ok(setup)
    }
}

fn ata(owner: &Address, mint: &Address) -> Address {
    Address::find_program_address(&[owner.as_ref(), TOKEN_2022.as_ref(), mint.as_ref()], &ASSOCIATED_TOKEN).0
}

fn set_token_2022_state(svm: &mut LiteSVM, address: Address, data: Vec<u8>) -> Result<(), Failure> {
    let account = Account {
        lamports: svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: TOKEN_2022,
        executable: false,
        rent_epoch: 0,
    };
    svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))
}

/// Both fee epochs use the same rate so the fixture works at any slot.
fn fee_mint(svm: &mut LiteSVM, mint: Address, basis_points: u16) -> Result<(), Failure> {
    let fee = [&0u64.to_le_bytes()[..], &MAXIMUM_FEE.to_le_bytes(), &basis_points.to_le_bytes()].concat();
    let config = [&[0; 72][..], &fee, &fee].concat();
    let length = u16::try_from(config.len()).map_err(|error| failure(error.to_string()))?;
    let mint_data = [
        &[0u8; 36][..],
        &FUNDING.to_le_bytes(),
        &[6, 1],
        &[0; 119],
        &[intents_spec::chain::token::ACCOUNT_TYPE_MINT],
        &TRANSFER_FEE_CONFIG.to_le_bytes(),
        &length.to_le_bytes(),
        &config,
    ]
    .concat();

    set_token_2022_state(svm, mint, mint_data)
}

fn fund_token_2022(setup: &mut Setup, mint: Address) -> Result<Address, Failure> {
    let owner = setup.sender.pubkey();
    let source = ata(&owner, &mint);
    let account = [
        mint.as_ref(),
        owner.as_ref(),
        &FUNDING.to_le_bytes(),
        &[0; 36],
        &[1],
        &[0; 56],
        &[intents_spec::chain::token::ACCOUNT_TYPE_ACCOUNT],
        &TRANSFER_FEE_AMOUNT.to_le_bytes(),
        &8u16.to_le_bytes(),
        &[0; 8],
    ]
    .concat();
    set_token_2022_state(&mut setup.svm, source, account)?;

    Ok(source)
}

#[test]
fn the_exact_payment_credits_its_named_recipient() {
    let mut setup = Setup::new(EXACT, EXACT_SOL).unwrap();
    let plan = setup.plan(Address::default(), PaymentRequest::Exact { amount: SOL }).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.sender]).unwrap();

    assert_eq!(setup.svm.get_balance(&setup.recipient), Some(SOL));
}

fn fund_spl(setup: &mut Setup, mint: &Address, amount: u64) -> Result<Address, Failure> {
    let sender = setup.sender.pubkey();
    let source = associated_token_account(&sender, mint);
    set_mint(&mut setup.svm, mint, 6)?;
    set_token_account(&mut setup.svm, &source, mint, &sender, amount)?;

    Ok(source)
}

#[test]
fn exact_spl_payment_credits_the_named_mint_and_recipient() {
    let mut setup = Setup::new(EXACT, EXACT_SPL).unwrap();
    let mint = Keypair::new().pubkey();
    let source = fund_spl(&mut setup, &mint, FUNDING).unwrap();

    let plan = setup.plan(mint, PaymentRequest::Exact { amount: GROSS }).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.sender]).unwrap();

    let destination = associated_token_account(&setup.recipient, &mint);
    assert_eq!(token_amount(&setup.svm, &source), Some(FUNDING - GROSS));
    assert_eq!(token_amount(&setup.svm, &destination), Some(GROSS));
}

#[test]
fn full_balance_payment_credits_the_recipient_and_closes_the_source() {
    let mut setup = Setup::new(ALL, ALL_SPL).unwrap();
    let mint = Keypair::new().pubkey();
    let source = fund_spl(&mut setup, &mint, FUNDING).unwrap();

    let plan = setup.plan(mint, PaymentRequest::FullBalance { minimum: FUNDING }).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.sender]).unwrap();

    let destination = associated_token_account(&setup.recipient, &mint);
    assert!(setup.svm.get_account(&source).is_none());
    assert_eq!(token_amount(&setup.svm, &destination), Some(FUNDING));
}

#[test]
fn full_balance_token_2022_payment_credits_the_net_amount_and_closes_the_source() {
    let mut setup = Setup::new(ALL, TOKEN_2022_ALL).unwrap();
    let mint = Keypair::new().pubkey();
    fee_mint(&mut setup.svm, mint, 100).unwrap();
    let source = fund_token_2022(&mut setup, mint).unwrap();

    let plan = setup.plan(mint, PaymentRequest::FullBalance { minimum: FULL_BALANCE_RECEIPT }).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.sender]).unwrap();

    assert!(setup.svm.get_account(&source).is_none());
    assert_eq!(token_amount(&setup.svm, &ata(&setup.recipient, &mint)), Some(FULL_BALANCE_RECEIPT));
}

#[test]
fn the_net_payment_accepts_a_fee_within_its_receipt_bound() {
    let mut setup = Setup::net_payment().unwrap();
    let mint = Keypair::new().pubkey();
    fee_mint(&mut setup.svm, mint, 100).unwrap();
    let source = fund_token_2022(&mut setup, mint).unwrap();

    let plan = setup.plan(mint, PaymentRequest::Net { gross: GROSS, minimum: MIN_RECEIPT }).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.sender]).unwrap();

    assert_eq!(token_amount(&setup.svm, &source), Some(FUNDING - GROSS));
    assert_eq!(token_amount(&setup.svm, &ata(&setup.recipient, &mint)), Some(MIN_RECEIPT));
}

#[test]
fn the_net_payment_rolls_back_when_a_higher_fee_cuts_the_receipt() {
    let mut setup = Setup::net_payment().unwrap();
    let mint = Keypair::new().pubkey();
    fee_mint(&mut setup.svm, mint, 100).unwrap();
    let source = fund_token_2022(&mut setup, mint).unwrap();

    let plan = setup.plan(mint, PaymentRequest::Net { gross: GROSS, minimum: MIN_RECEIPT }).unwrap();
    fee_mint(&mut setup.svm, mint, 200).unwrap();
    let rejected = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.sender]).unwrap_err();

    assert!(rejected.is(RegistryError::PostconditionFailed), "{rejected}");
    assert_eq!(token_amount(&setup.svm, &source), Some(FUNDING));
    assert_eq!(token_amount(&setup.svm, &ata(&setup.recipient, &mint)), None);
}
