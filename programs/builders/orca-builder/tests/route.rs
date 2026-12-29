//! The swap that the Orca route of `intents-service` prices, run by the builder and the
//! Whirlpool program over devnet's SOL/USDC pools at one slot each. The route's test pins the same
//! output for the same fixture (`tooling/service/src/services/orca_route/tests.rs`).

#[allow(dead_code, reason = "each test file uses part of the shared helpers")]
mod common;

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_program_testing::{fixture_program, load_fixture_accounts, send, spl_token_account, Documents};
use solana_address::Address;

use common::{
    balance, prepare, token_address, Wallets, SWAP_INTERFACE, SWAP_QUOTE_IMPLEMENTATION, SWAP_QUOTE_INTERFACE,
    WHIRLPOOL,
};

const DEEP_POOL: Address = Address::from_str_const("75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE");
const SHALLOW_POOL: Address = Address::from_str_const("5GPCnpWwoDayCP5FVCJT1cS7dePufC5FrjPTVvPoUYnm");
const DEVNET_USDC: Address = Address::from_str_const("4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU");
const SYSTEM_PROGRAM: Address = Address::from_str_const("11111111111111111111111111111111");

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/orca_builder.so");
const DEEP_ACCOUNTS: &str = include_str!("../fixtures/devnet-75cF-accounts.json");
const SHALLOW_ACCOUNTS: &str = include_str!("../fixtures/devnet-5GPC-accounts.json");
const TO_SOL_1X: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/implementations/orca/whirlpools/swap/toSol.json");
const SWAP_2: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/swap.json");
const TO_SOL_2: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/implementations/orca/whirlpools/swap/toSol.json");

const SOL: u64 = 1_000_000_000;
const USDC: u64 = 1_000_000;
/// The lamports that the route quotes for 1 USDC in the deep fixture.
const USDC_FOR_SOL_IN_75CF: u64 = 102_238_679;
/// Lamports that the owner holds for the rent of a wrapped SOL account.
const OWNER_FLOAT: u64 = SOL.div_euclid(100);
/// The Whirlpool error `AmountOutBelowMinimum`.
const AMOUNT_OUT_BELOW_MINIMUM: u32 = 6036;

fn setup(fixture: &str) -> Result<(LiteSVM, Wallets), String> {
    let debug = |error: &dyn core::fmt::Debug| format!("{error:?}");
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(orca_builder::id(), BUILDER_PROGRAM).map_err(|error| debug(&error))?;
    let whirlpool = fixture_program(env!("CARGO_MANIFEST_DIR"), "whirlpool.so")?;
    svm.add_program(WHIRLPOOL, &whirlpool).map_err(|error| debug(&error))?;
    load_fixture_accounts(&mut svm, fixture)?;

    let wallets = Wallets { fee_payer: Keypair::new(), owner: Keypair::new() };
    let owner = wallets.owner.pubkey();
    svm.airdrop(&wallets.fee_payer.pubkey(), SOL).map_err(|failed| debug(&failed.err))?;
    svm.airdrop(&owner, OWNER_FLOAT).map_err(|failed| debug(&failed.err))?;
    let usdc = spl_token_account(&DEVNET_USDC, &owner, USDC);
    svm.set_account(token_address(&owner, &DEVNET_USDC)?, usdc).map_err(|error| debug(&error))?;

    Ok((svm, wallets))
}

/// The documents of one version of the swap. The 1.x documents stay published beside 2.0.0.
#[derive(Clone, Copy)]
enum Version {
    One,
    Two,
}

/// A swap of 1 USDC for at least `min_out` lamports in `pool`. In 2.0.0 the pool is an input of
/// the Orca implementation.
fn usdc_for_sol(wallets: &Wallets, pool: &Address, min_out: u64, version: Version) -> Result<Documents, String> {
    let major = match version {
        Version::One => 1,
        Version::Two => 2,
    };
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent",
             "interface": "solana.org/token.swap@^{major}",
             "implementation": "chewing.glass/orca.whirlpools.swap.toSol@^{major}",
             "inputs": {{ "owner": "{}", "sell": "{DEVNET_USDC}", "buy": "{SYSTEM_PROGRAM}", "amount": "{USDC}", "minOut": "{min_out}", "pool": "{pool}" }} }}"#,
        wallets.owner.pubkey(),
    );
    let fee_payer = wallets.fee_payer.pubkey();

    match version {
        Version::One => Documents::compile(
            &[SWAP_QUOTE_INTERFACE, SWAP_INTERFACE],
            &[SWAP_QUOTE_IMPLEMENTATION, TO_SOL_1X],
            &intent,
            &fee_payer,
        )
        .map(Documents::built_only),
        Version::Two => Documents::compile(&[SWAP_2], &[TO_SOL_2], &intent, &fee_payer).map(Documents::built_only),
    }
}

#[test]
fn the_deep_pool_pays_what_the_route_quotes() {
    for version in [Version::One, Version::Two] {
        let (mut svm, wallets) = setup(DEEP_ACCOUNTS).unwrap();
        let owner = wallets.owner.pubkey();
        let documents = usdc_for_sol(&wallets, &DEEP_POOL, USDC_FOR_SOL_IN_75CF, version).unwrap();
        let plan = prepare(&svm, &documents).unwrap().plan;

        send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

        let lamports = svm.get_account(&owner).map_or(0, |account| account.lamports);
        assert_eq!(lamports, OWNER_FLOAT + USDC_FOR_SOL_IN_75CF);
        assert_eq!(balance(&svm, &owner, &DEVNET_USDC).unwrap(), 0);
    }
}

#[test]
fn the_shallow_pool_fails_the_deep_pools_quote() {
    for version in [Version::One, Version::Two] {
        let (svm, wallets) = setup(SHALLOW_ACCOUNTS).unwrap();

        let result = prepare(&svm, &usdc_for_sol(&wallets, &SHALLOW_POOL, USDC_FOR_SOL_IN_75CF, version).unwrap());
        let error = format!("{:?}", result.err());

        assert!(error.contains(&format!("Custom({AMOUNT_OUT_BELOW_MINIMUM})")), "{error}");
    }
}
