//! Kamino Lend deposits and withdrawals from a Squads vault, over the mainnet reserve fixtures of
//! `kamino-builder`. The proposal stores an `execute` of the intent. Another wallet then deposits
//! into the reserve and slots pass, so the reserve's amounts and exchange rate change before the
//! stored intent runs. `execute` builds the intent when it runs.

use anchor_v2_testing::{Keypair, Signer};
use intents_program_testing::{fixture_program, load_fixture_accounts, prepare};

use super::*;
use crate::intents::intent_text;
use crate::svm::send_plan;
use crate::token::{associated_token_account, set_token_account, token_amount};

const KAMINO_BUILDER: &[u8] = include_bytes!("../../../../../target/deploy/kamino_builder.so");
const KAMINO_BUILDER_PROGRAM: Address = Address::from_str_const("Kmno87sLqfeVMMXmcvcGcj2HeMk9BvjqDj7D2zjohdu");
const KAMINO_FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../builders/kamino-builder");
const KLEND: Address = Address::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
const SYSTEM_PROGRAM: Address = Address::from_str_const("11111111111111111111111111111111");
const USDC: Address = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
const UNIT: u64 = 1_000_000;
/// What each proposal moves: 50 USDC, 0.05 SOL, or 50 collateral tokens.
pub(crate) const AMOUNT: u64 = 50 * UNIT;
const SLOTS_BETWEEN: u64 = 1_000;
/// The rent of the vault's new collateral account, which the vault funds.
const TOKEN_ACCOUNT_RENT: u64 = 2_039_280;

/// A reserve of the main market, and the implementations that deposit and withdraw its asset.
pub(crate) struct Lend {
    accounts: &'static str,
    reserve: Address,
    asset: Address,
    collateral_mint: Address,
    deposit: &'static str,
    withdraw: &'static str,
}

/// What a proposal states: a deposit of an amount of the asset, or a withdrawal of an amount of
/// shares.
#[derive(Clone, Copy)]
pub(crate) enum Move {
    Deposit,
    Withdraw,
}

impl Move {
    fn interface(self) -> &'static str {
        match self {
            Self::Deposit => "vault.deposit",
            Self::Withdraw => "vault.withdraw",
        }
    }
}

pub(crate) const USDC_LEND: Lend = Lend {
    accounts: include_str!("../../../../../builders/kamino-builder/fixtures/lend-accounts.json"),
    reserve: Address::from_str_const("D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59"),
    asset: USDC,
    collateral_mint: Address::from_str_const("B8V6WVjPxW1UGwVDfxH2d2r8SyT4cqn7dQRK6XneVa7D"),
    deposit: "kamino.lend.vault.deposit",
    withdraw: "kamino.lend.vault.withdraw",
};

const SOL_LEND: Lend = Lend {
    accounts: include_str!("../../../../../builders/kamino-builder/fixtures/lend-sol-accounts.json"),
    reserve: Address::from_str_const("d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q"),
    asset: SYSTEM_PROGRAM,
    collateral_mint: Address::from_str_const("2UywZrUdyqs5vDchy7fKQJKau2RVyuzBev2XKGPDSiX1"),
    deposit: "kamino.lend.vault.deposit.sol",
    withdraw: "kamino.lend.vault.withdraw.sol",
};

impl Lend {
    fn implementation(&self, step: Move) -> &'static str {
        match step {
            Move::Deposit => self.deposit,
            Move::Withdraw => self.withdraw,
        }
    }

    /// `owner` deposits `amount` for at least one share, or redeems `amount` shares for at least one
    /// unit of the asset.
    fn inputs(&self, step: Move, owner: &Address, amount: u64) -> String {
        let amounts = match step {
            Move::Deposit => format!(r#""amount": "{amount}", "minShares": "1""#),
            Move::Withdraw => format!(r#""shares": "{amount}", "minAmount": "1""#),
        };

        format!(r#"{{ "owner": "{owner}", "vault": "{}", "asset": "{}", {amounts} }}"#, self.reserve, self.asset)
    }

    fn texts(&self, step: Move) -> Result<[String; 2], Failure> {
        let interface = read(&format!("interfaces/{}", step.interface()))?;

        Ok([interface, read(&format!("implementations/{}", self.implementation(step)))?])
    }

    /// The catalog that holds the stated intent's documents.
    pub(crate) fn catalog(&self, organization: &Organization, step: Move) -> Result<Catalog, Failure> {
        let [interface, implementation] = self.texts(step)?;
        let mut catalog = catalog(organization);
        catalog.compile_interface(&interface).map_err(report)?;
        catalog.compile_implementation(&implementation).map_err(report)?;

        Ok(catalog)
    }

    pub(crate) fn intent(&self, step: Move, owner: &Address, amount: u64) -> String {
        intent_text(step.interface(), self.implementation(step), &self.inputs(step, owner, amount))
    }

    fn documents(&self, setup: &Setup, step: Move, owner: &Address, amount: u64) -> Result<Documents, Failure> {
        let [interface, implementation] = self.texts(step)?;

        compile(&setup.organization, &interface, &implementation, &self.intent(step, owner, amount), owner)
    }

    pub(super) fn stated(&self, step: Move, owner: &Address, amount: u64) -> String {
        stated_text(step.interface(), self.implementation(step), &self.inputs(step, owner, amount))
    }

    /// Gives `owner` `amount` of the asset: USDC in its token account, or SOL.
    fn fund(&self, svm: &mut LiteSVM, owner: &Address, amount: u64) -> Result<(), Failure> {
        match self.asset == USDC {
            true => set_token_account(svm, &associated_token_account(owner, &USDC), &USDC, owner, amount),
            false => svm.airdrop(owner, amount).map(drop).map_err(|failed| failure(format!("{:?}", failed.err))),
        }
    }

    /// Gives `owner` 1,000 units of the asset and 100 collateral tokens.
    pub(crate) fn hold(&self, svm: &mut LiteSVM, owner: &Address) -> Result<(), Failure> {
        self.fund(svm, owner, 1_000 * UNIT)?;
        let collateral = associated_token_account(owner, &self.collateral_mint);

        set_token_account(svm, &collateral, &self.collateral_mint, owner, 100 * UNIT)
    }
}

/// A multisig whose vault holds 1,000 USDC, 5 SOL, and 100 collateral tokens, with the deposit and
/// the withdrawal published and approved.
fn kamino_setup(lend: &Lend) -> Result<(Setup, Keypair), Failure> {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS)?;
    load_lend(&mut setup, lend)?;

    Ok((setup, member))
}

/// Loads Kamino Lend and its builder, publishes the deposit and the withdrawal, and funds the
/// multisig's vault.
pub(super) fn load_lend(setup: &mut Setup, lend: &Lend) -> Result<(), Failure> {
    publish_lend(&mut setup.svm, &setup.organization, lend)?;

    lend.hold(&mut setup.svm, &setup.vault)
}

/// Loads Kamino Lend and its builder, and publishes the deposit and the withdrawal under
/// `organization`.
pub(crate) fn publish_lend(svm: &mut LiteSVM, organization: &Organization, lend: &Lend) -> Result<(), Failure> {
    let debug = |error: &dyn core::fmt::Debug| failure(format!("{error:?}"));
    let klend = fixture_program(KAMINO_FIXTURES, "klend.so").map_err(failure)?;
    svm.add_program(KAMINO_BUILDER_PROGRAM, KAMINO_BUILDER).map_err(|error| debug(&error))?;
    svm.add_program(KLEND, &klend).map_err(|error| debug(&error))?;
    load_fixture_accounts(svm, lend.accounts).map_err(failure)?;

    for step in [Move::Deposit, Move::Withdraw] {
        let [interface, implementation] = lend.texts(step)?;
        let mut catalog = catalog(organization);
        let interface = catalog.compile_interface(&interface).map_err(report)?.bytes.clone();
        let implementation = catalog.compile_implementation(&implementation).map_err(report)?.bytes.clone();
        let interface = Named { name: step.interface(), document: &interface };
        let implementation = Named { name: lend.implementation(step), document: &implementation };
        organization.publish_approved(svm, &interface, &implementation)?;
    }

    Ok(())
}

/// Another wallet deposits `amount` into the reserve directly.
fn deposit_elsewhere(setup: &mut Setup, lend: &Lend, amount: u64) -> Result<(), Failure> {
    let depositor = funded(&mut setup.svm, SOL)?;
    lend.fund(&mut setup.svm, &depositor.pubkey(), amount)?;

    let documents = lend.documents(setup, Move::Deposit, &depositor.pubkey(), amount)?;
    let plan = prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))?;

    send_plan(&mut setup.svm, &plan, &[&depositor]).map(drop)
}

/// The member proposes `step` of [`AMOUNT`], another wallet deposits, and slots pass. The member
/// then approves the proposal and executes it.
fn propose_then_execute(
    setup: &mut Setup,
    lend: &Lend,
    step: Move,
    member: &Keypair,
    rent_cap: Option<u64>,
) -> Result<(), Failure> {
    let transaction = lend.stated(step, &setup.vault, AMOUNT);
    let options = ProposalOptions { rent_cap, ..ProposalOptions::default() };
    let plan = propose(setup, lend.catalog(&setup.organization, step)?, &transaction, &member.pubkey(), &options)?;
    send_plan(&mut setup.svm, &plan, &[member])?;

    deposit_elsewhere(setup, lend, 500 * UNIT)?;
    let slot = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    setup.svm.warp_to_slot(slot.saturating_add(SLOTS_BETWEEN));

    let approve = vote_plan(setup, Vote::Approve, NEXT_INDEX, &member.pubkey())?;
    send_plan(&mut setup.svm, &approve, &[member])?;
    let execute = vote_plan(setup, Vote::Execute, NEXT_INDEX, &member.pubkey())?;

    send_plan(&mut setup.svm, &execute, &[member]).map(drop)
}

fn shares(setup: &Setup, lend: &Lend) -> u64 {
    token_amount(&setup.svm, &associated_token_account(&setup.vault, &lend.collateral_mint)).unwrap_or(0)
}

#[test]
fn a_vault_deposits_usdc_into_kamino_lend_after_the_reserve_changes() {
    let (mut setup, member) = kamino_setup(&USDC_LEND).unwrap();
    let collateral = associated_token_account(&setup.vault, &USDC_LEND.collateral_mint);
    setup.svm.set_account(collateral, solana_account::Account::default()).unwrap();

    propose_then_execute(&mut setup, &USDC_LEND, Move::Deposit, &member, Some(TOKEN_ACCOUNT_RENT)).unwrap();

    let usdc = token_amount(&setup.svm, &associated_token_account(&setup.vault, &USDC));
    assert_eq!(usdc, Some(1_000 * UNIT - AMOUNT));
    assert!(shares(&setup, &USDC_LEND) > 0);
}

#[test]
fn a_vault_deposits_sol_into_kamino_lend_after_the_reserve_changes() {
    let (mut setup, member) = kamino_setup(&SOL_LEND).unwrap();
    let before = lamports(&setup.svm, &setup.vault);

    propose_then_execute(&mut setup, &SOL_LEND, Move::Deposit, &member, None).unwrap();

    assert_eq!(before.saturating_sub(lamports(&setup.svm, &setup.vault)), AMOUNT);
    assert!(shares(&setup, &SOL_LEND) > 100 * UNIT);
}

#[test]
fn a_vault_withdraws_usdc_from_kamino_lend_after_the_reserve_changes() {
    let (mut setup, member) = kamino_setup(&USDC_LEND).unwrap();

    propose_then_execute(&mut setup, &USDC_LEND, Move::Withdraw, &member, None).unwrap();

    let usdc = token_amount(&setup.svm, &associated_token_account(&setup.vault, &USDC)).unwrap_or(0);
    assert_eq!(shares(&setup, &USDC_LEND), 100 * UNIT - AMOUNT);
    assert!(usdc > 1_000 * UNIT + AMOUNT, "{usdc}");
}

#[test]
fn a_vault_withdraws_sol_from_kamino_lend_after_the_reserve_changes() {
    let (mut setup, member) = kamino_setup(&SOL_LEND).unwrap();
    let before = lamports(&setup.svm, &setup.vault);

    propose_then_execute(&mut setup, &SOL_LEND, Move::Withdraw, &member, None).unwrap();

    assert_eq!(shares(&setup, &SOL_LEND), 100 * UNIT - AMOUNT);
    assert!(lamports(&setup.svm, &setup.vault) > before + AMOUNT);
}

/// The vault funds its new collateral account. The guards bound what the vault loses beyond the
/// deposit by the proposal's rent cap, which is zero when the proposal sets none.
#[test]
fn a_first_deposit_without_a_rent_cap_fails_when_it_runs() {
    let (mut setup, member) = kamino_setup(&USDC_LEND).unwrap();
    let collateral = associated_token_account(&setup.vault, &USDC_LEND.collateral_mint);
    setup.svm.set_account(collateral, solana_account::Account::default()).unwrap();

    let failed = propose_then_execute(&mut setup, &USDC_LEND, Move::Deposit, &member, None).unwrap_err();

    assert!(failed.to_string().contains("postcondition: Violated"), "{failed}");
    assert_eq!(shares(&setup, &USDC_LEND), 0);
}
