//! The USDT market of the Jupiter Lend main market in LiteSVM, and the planner over it.
//!
//! The crate's `fixtures/` holds the lending and liquidity programs and the market accounts, dumped
//! from mainnet at slot 468716943. `jupiter_lend_usdt_market.bin` is a list of records: the address,
//! the owner, the lamports (u64le), the data length (u32le), and the data.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{Plan, PlanError};
use intents_program_testing::{fixture_program, prepare, spl_token_account, svm, Documents};
use solana_account::Account;
use solana_address::Address;
use solana_clock::Clock;

const VAULT_DEPOSIT: &str =
    include_str!("../../../../../definitions/solana.org/compiled/interfaces/vault/deposit.json");
const VAULT_WITHDRAW: &str =
    include_str!("../../../../../definitions/solana.org/compiled/interfaces/vault/withdraw.json");
const DEPOSIT_IMPLEMENTATION: &str =
    include_str!("../../../../../definitions/chewing.glass/compiled/implementations/jupiter/lend/vault/deposit.json");
const WITHDRAW_IMPLEMENTATION: &str =
    include_str!("../../../../../definitions/chewing.glass/compiled/implementations/jupiter/lend/vault/withdraw.json");

pub const MARKET: &[u8] = include_bytes!("../../fixtures/jupiter_lend_usdt_market.bin");

pub const LENDING_PROGRAM: Address = Address::from_str_const("jup3YeL8QhtSx1e253b2FDvsMNC87fDrgQZivbrndc9");
const LIQUIDITY_PROGRAM: Address = Address::from_str_const("jupeiUmn818Jg1ekPURTpr4mFo29p46vygyykFJ3wZC");
const TOKEN_PROGRAM: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ATA_PROGRAM: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

pub const USDT: Address = Address::from_str_const("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB");
pub const JLUSDT: Address = Address::from_str_const("Cmn4v2wipYV41dkakDvCgFJpxhtaaKt11NyWV8pjSE8A");
pub const VAULT: Address = Address::from_str_const("F7tLdeF2YZZex9MR8HgGggyFiz7UU2UgUube2tmfwNPE");

/// One USDT, and one jlUSDT. Both mints have 6 decimals.
pub const UNIT: u64 = 1_000_000;
/// A time after the last update of the dumped market, so that the market accrues forward.
const NOW: i64 = 1_794_528_000;
const SOL: u64 = 1_000_000_000;
const RECORD_HEADER: usize = 76;

pub struct Wallets {
    pub fee_payer: Keypair,
    pub owner: Keypair,
}

pub struct Setup {
    pub svm: LiteSVM,
    pub wallets: Wallets,
}

pub struct FixtureAccount {
    pub address: Address,
    pub account: Account,
}

/// The amount that an intent moves and the least that it accepts back.
pub struct Amounts {
    pub amount: u64,
    pub floor: u64,
}

/// Why a test intent has no plan: its documents do not compile, or the planner fails.
#[derive(Debug)]
pub enum Failure {
    Compile(#[expect(dead_code, reason = "a test that unwraps prints the findings through Debug")] String),
    Plan(PlanError),
}

pub fn setup() -> Result<Setup, String> {
    let mut svm = svm()?;
    let lending = fixture_program(env!("CARGO_MANIFEST_DIR"), "jupiter_lend_lending.so")?;
    let liquidity = fixture_program(env!("CARGO_MANIFEST_DIR"), "jupiter_lend_liquidity.so")?;
    svm.add_program(LENDING_PROGRAM, &lending).map_err(|error| format!("{error:?}"))?;
    svm.add_program(LIQUIDITY_PROGRAM, &liquidity).map_err(|error| format!("{error:?}"))?;

    for fixture in market_accounts(MARKET)? {
        svm.set_account(fixture.address, fixture.account).map_err(|error| format!("{error:?}"))?;
    }

    let mut clock: Clock = svm.get_sysvar();
    clock.unix_timestamp = NOW;
    svm.set_sysvar(&clock);

    let wallets = Wallets { fee_payer: Keypair::new(), owner: Keypair::new() };
    svm.airdrop(&wallets.fee_payer.pubkey(), SOL).map_err(|failed| format!("{:?}", failed.err))?;
    svm.airdrop(&wallets.owner.pubkey(), SOL).map_err(|failed| format!("{:?}", failed.err))?;

    Ok(Setup { svm, wallets })
}

pub fn market_accounts(mut bytes: &[u8]) -> Result<Vec<FixtureAccount>, String> {
    let mut accounts = Vec::new();

    while let Some((header, rest)) = bytes.split_first_chunk::<RECORD_HEADER>() {
        let (address, header) = header.split_first_chunk::<32>().ok_or("no address")?;
        let (owner, header) = header.split_first_chunk::<32>().ok_or("no owner")?;
        let (lamports, header) = header.split_first_chunk::<8>().ok_or("no lamports")?;
        let length = u32::from_le_bytes(*header.first_chunk::<4>().ok_or("no length")?);
        let (data, rest) = rest
            .split_at_checked(usize::try_from(length).map_err(|_| "the length is over usize")?)
            .ok_or("the data is cut")?;

        accounts.push(FixtureAccount {
            address: Address::new_from_array(*address),
            account: Account {
                lamports: u64::from_le_bytes(*lamports),
                data: data.to_vec(),
                owner: Address::new_from_array(*owner),
                executable: false,
                rent_epoch: 0,
            },
        });

        bytes = rest;
    }

    if !bytes.is_empty() {
        return Err("the fixture ends inside a record".into());
    }

    Ok(accounts)
}

pub fn ata(owner: &Address, mint: &Address) -> Address {
    let seeds = [owner.as_ref(), TOKEN_PROGRAM.as_ref(), mint.as_ref()];

    Address::find_program_address(&seeds, &ATA_PROGRAM).0
}

/// Puts `amount` of `mint` in the owner's associated token account, and returns its address.
pub fn fund(svm: &mut LiteSVM, owner: &Address, mint: &Address, amount: u64) -> Result<Address, String> {
    let address = ata(owner, mint);
    svm.set_account(address, spl_token_account(mint, owner, amount)).map_err(|error| format!("{error:?}"))?;

    Ok(address)
}

/// Sets the status byte of a liquidity account, which locks the protocol or pauses one position.
pub fn set_status(svm: &mut LiteSVM, address: &str, status_offset: usize) -> Result<(), String> {
    let address = address.parse().map_err(|error| format!("{error:?}"))?;
    let mut account = svm.get_account(&address).ok_or("no account")?;
    *account.data.get_mut(status_offset).ok_or("no status byte")? = 1;

    svm.set_account(address, account).map_err(|error| format!("{error:?}"))
}

/// Sets the asset atoms that one share buys, with 12 decimals. The vault holds the price.
pub fn set_share_price(svm: &mut LiteSVM, price: u64) -> Result<(), String> {
    const TOKEN_EXCHANGE_PRICE: core::ops::Range<usize> = 115..123;

    let mut account = svm.get_account(&VAULT).ok_or("no vault")?;
    account.data.get_mut(TOKEN_EXCHANGE_PRICE).ok_or("no price")?.copy_from_slice(&price.to_le_bytes());

    svm.set_account(VAULT, account).map_err(|error| format!("{error:?}"))
}

pub fn balance(svm: &LiteSVM, address: &Address) -> Option<u64> {
    let account = svm.get_account(address)?;

    account.data.get(64..)?.first_chunk::<8>().map(|amount| u64::from_le_bytes(*amount))
}

pub fn signers(wallets: &Wallets) -> [&Keypair; 2] {
    [&wallets.fee_payer, &wallets.owner]
}

pub fn deposit_plan(setup: &Setup, vault: &Address, asset: &Address, amounts: Amounts) -> Result<Plan, Failure> {
    let inputs = format!(
        r#""vault": "{vault}", "asset": "{asset}", "amount": "{}", "minShares": "{}""#,
        amounts.amount, amounts.floor
    );

    plan(setup, "vault.deposit", [VAULT_DEPOSIT, DEPOSIT_IMPLEMENTATION], &inputs)
}

pub fn withdraw_plan(setup: &Setup, amounts: Amounts) -> Result<Plan, Failure> {
    let inputs = format!(
        r#""vault": "{VAULT}", "asset": "{USDT}", "shares": "{}", "minAmount": "{}""#,
        amounts.amount, amounts.floor
    );

    plan(setup, "vault.withdraw", [VAULT_WITHDRAW, WITHDRAW_IMPLEMENTATION], &inputs)
}

/// The plan of the `name` interface through its Jupiter Lend implementation. `inputs` follow the
/// owner.
fn plan(setup: &Setup, name: &str, definitions: [&str; 2], inputs: &str) -> Result<Plan, Failure> {
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/{name}@^1",
  "implementation": "chewing.glass/jupiter.lend.{name}@^1",
  "inputs": {{ "owner": "{}", {inputs} }}
}}"#,
        setup.wallets.owner.pubkey(),
    );
    let [interface, implementation] = definitions;
    let documents = Documents::compile(&[interface], &[implementation], &intent, &setup.wallets.fee_payer.pubkey())
        .map(Documents::built_only)
        .map_err(Failure::Compile)?;

    prepare(&setup.svm, &documents).map_err(Failure::Plan)
}
