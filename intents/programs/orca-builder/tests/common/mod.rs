//! The LiteSVM setup of the plan tests: the Whirlpool program and the mainnet USDC/USDT pool from
//! mainnet fixtures, at the fixture's clock, and an owner with USDC or USDT.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use solana_address::Address;

use sdp_intents_planner::{Plan, PlanError};
use sdp_intents_program_testing::{
    fixture_program, load_fixture_accounts, prepare_recorded, spl_token_account, Documents,
};

pub const POOL: Address = Address::from_str_const("4fuUiYxTQ6QCrdSq9ouBYcTM7bqSwYTSyLueGZLTy4T4");
pub const USDC: Address = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
pub const USDT: Address = Address::from_str_const("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB");
pub const TOKEN_PROGRAM: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const WHIRLPOOL: Address = Address::from_str_const("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc");

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/orca_builder.so");
const FIXTURE_ACCOUNTS: &str = include_str!("../../fixtures/accounts.json");

pub const SWAP_INTERFACE: &str = include_str!("../../../../fixtures/definitions/swap-1.x/interfaces/token/swap.json");
pub const SWAP_QUOTE_INTERFACE: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/interfaces/token/swap/quote.json");
pub const SWAP_QUOTE_IMPLEMENTATION: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/implementations/orca/whirlpools/swap/quote.json");
pub const SWAP_IMPLEMENTATION: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/implementations/orca/whirlpools/swap.json");

const SOL: u64 = 1_000_000_000;

pub struct Wallets {
    pub fee_payer: Keypair,
    pub owner: Keypair,
}

pub struct Setup {
    pub svm: LiteSVM,
    pub wallets: Wallets,
}

/// The owner's balances, in base units. A zero balance has no token account.
pub struct Holdings {
    pub usdc: u64,
    pub usdt: u64,
}

pub fn setup(holdings: Holdings) -> Result<Setup, String> {
    let mut svm = sdp_intents_program_testing::svm()?;
    svm.add_program(orca_builder::id(), BUILDER_PROGRAM).map_err(debug)?;
    svm.add_program(WHIRLPOOL, &fixture_program(env!("CARGO_MANIFEST_DIR"), "whirlpool.so")?).map_err(debug)?;
    load_fixture_accounts(&mut svm, FIXTURE_ACCOUNTS)?;

    let wallets = Wallets { fee_payer: Keypair::new(), owner: Keypair::new() };
    svm.airdrop(&wallets.fee_payer.pubkey(), SOL).map_err(|failed| format!("{:?}", failed.err))?;

    let owner = wallets.owner.pubkey();
    let balances = [(USDC, holdings.usdc), (USDT, holdings.usdt)];

    for (mint, amount) in balances.into_iter().filter(|(_, amount)| *amount > 0) {
        svm.set_account(token_address(&owner, &mint)?, spl_token_account(&mint, &owner, amount)).map_err(debug)?;
    }

    Ok(Setup { svm, wallets })
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}

pub fn token_address(owner: &Address, mint: &Address) -> Result<Address, String> {
    sdp_intents_builder::offchain::find_associated_token_address(owner, mint, &TOKEN_PROGRAM)
        .ok_or("no token address".into())
}

pub fn balance(svm: &LiteSVM, owner: &Address, mint: &Address) -> Result<u64, String> {
    let Some(account) = svm.get_account(&token_address(owner, mint)?) else {
        return Ok(0);
    };
    let amount = account.data.get(64..72).and_then(|bytes| bytes.first_chunk::<8>()).ok_or("not a token account")?;

    Ok(u64::from_le_bytes(*amount))
}

/// A swap of `amount` of `sell` for at least `min_out` of `buy` in `pool`, with no onchain check
/// of the registry, which LiteSVM does not hold.
pub struct Swap {
    pub sell: Address,
    pub buy: Address,
    pub amount: u64,
    pub min_out: u64,
    pub pool: Address,
}

pub fn swap_documents(wallets: &Wallets, swap: &Swap) -> Result<Documents, String> {
    let intent = format!(
        r#"{{
  "spec": "sdp-intents@1.0",
  "kind": "intent",
  "interface": "chewing.glass/token.swap@^1",
  "implementation": "chewing.glass/orca.whirlpools.swap@^1",
  "inputs": {{ "owner": "{}", "sell": "{}", "buy": "{}", "amount": "{}", "minOut": "{}", "pool": "{}" }},
  "options": {{ "verifyIntent": false }}
}}"#,
        wallets.owner.pubkey(),
        swap.sell,
        swap.buy,
        swap.amount,
        swap.min_out,
        swap.pool,
    );

    Documents::compile(
        &[SWAP_QUOTE_INTERFACE, SWAP_INTERFACE],
        &[SWAP_QUOTE_IMPLEMENTATION, SWAP_IMPLEMENTATION],
        &intent,
        &wallets.fee_payer.pubkey(),
    )
}

/// The plan and the number of builder simulations before it.
pub struct Measured {
    pub plan: Plan,
    pub builder_rounds: usize,
}

pub fn prepare(svm: &LiteSVM, documents: &Documents) -> Result<Measured, PlanError> {
    let prepared = prepare_recorded(svm, documents)?;
    let builder_rounds = prepared.simulations.len().saturating_sub(1);

    Ok(Measured { plan: prepared.plan, builder_rounds })
}
