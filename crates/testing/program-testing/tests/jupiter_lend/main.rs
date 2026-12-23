//! The Jupiter Lend recipes on the mainnet programs in LiteSVM. The recipes check nothing, so these
//! tests pin each refusal that the lending program, the liquidity program, or a guard makes.

mod support;

use anchor_v2_testing::Signer;
use intents_planner::{Instruction, Plan, PlanError};
use intents_program_testing::{built, send};
use solana_address::Address;
use support::{
    ata, balance, deposit_plan, fund, market_accounts, set_share_price, set_status, setup, signers, withdraw_plan,
    Amounts, Failure, JLUSDT, LENDING_PROGRAM, MARKET, UNIT, USDT, VAULT,
};

const READONLY: u8 = 0;
/// The rent-exempt minimum of an account with no data.
const PREFUNDED_LAMPORTS: u64 = 890_880;
const WRITABLE: u8 = 1;
const WRITABLE_SIGNER: u8 = 3;

/// The market accounts of `getDepositContext` and `getWithdrawContext` in `@jup-ag/lend` 0.4.0.
const LENDING_ADMIN: &str = "5nmGjA4s7ATzpBQXC5RNceRpaJ7pYw2wKsNBWyuSAZV6";
const TOKEN_RESERVE: &str = "Enao27EWUV2fv3rUqwknJ1eRaM5aAeN5ijeCrM9tayRX";
const SUPPLY_POSITION: &str = "HVPCmWZ1TN4jUpmewkALAsHSFGLJ1YnYcfVjVai3Pcix";
const RATE_MODEL: &str = "6sAbVeSvEfjQGRAGg9W4PAfhB5qNhYiGdx6Fh9uVEsEC";
const LIQUIDITY_VAULT: &str = "4HTRHjdgy4VSVRcsumuzVFCgWywNhjGsD5oG3kqAt5vo";
const LIQUIDITY: &str = "7s1da8DduuBFqGra5bJBjpnvL5E9mGzCuMk1Qkh4or2Z";
const LIQUIDITY_PROGRAM: &str = "jupeiUmn818Jg1ekPURTpr4mFo29p46vygyykFJ3wZC";
const REWARDS_RATE_MODEL: &str = "AU7sGinWFZkurwrEdQ9Q8qMtgU6W3GNKfCeCnGQKcBeQ";
const REWARDS_PROGRAM: &str = "jup7TthsMgcR9Y3L277b8Eo9uboVSmu1utkuXHNUKar";
const CLAIM_ACCOUNT: &str = "CGgS9fo5ZCFm6weVBotQ7M9qVKuhLrVZnqXH7tee1SZ5";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";

/// The offsets of the status bytes in the liquidity and supply position accounts.
const LIQUIDITY_STATUS: usize = 72;
const SUPPLY_POSITION_STATUS: usize = 123;

fn base58(address: &Address) -> String {
    address.to_string()
}

fn metas(instruction: &Instruction) -> Vec<(String, u8)> {
    let address = |meta: &intents_planner::AccountMeta| base58(&Address::new_from_array(meta.address.0));

    instruction.accounts.iter().map(|meta| (address(meta), u8::from(meta.role))).collect()
}

fn named(accounts: &[(&str, u8)]) -> Vec<(String, u8)> {
    accounts.iter().map(|(address, role)| ((*address).to_owned(), *role)).collect()
}

fn lending_instruction(plan: &Plan) -> Option<&Instruction> {
    let lending = LENDING_PROGRAM.to_bytes();

    built(plan).iter().find(|instruction| instruction.program.0 == lending)
}

#[test]
fn the_fixture_holds_the_usdt_market() {
    let accounts = market_accounts(MARKET).unwrap();

    assert_eq!(accounts.len(), 11);
    assert!(accounts.iter().any(|fixture| fixture.address == VAULT && fixture.account.owner == LENDING_PROGRAM));
}

#[test]
fn deposits_usdt_into_a_new_share_account() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    let asset_account = fund(&mut setup.svm, &owner, &USDT, 250 * UNIT).unwrap();

    let plan = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 100 * UNIT, floor: 94 * UNIT }).unwrap();

    assert_eq!(built(&plan).len(), 2);
    assert_eq!(plan.intents[0].outputs, JLUSDT.to_bytes());
    assert!(plan.message.contains(&format!("\n\ndeposit 100 of {USDT} from {owner}")), "{}", plan.message);

    send(&mut setup.svm, &plan, &signers(&setup.wallets)).unwrap();

    let shares = balance(&setup.svm, &ata(&owner, &JLUSDT)).unwrap();
    assert_eq!(balance(&setup.svm, &asset_account), Some(150 * UNIT));
    assert!((94 * UNIT..100 * UNIT).contains(&shares), "{shares} shares");
}

/// Anyone can send lamports to the owner's share account before it exists. The account is still
/// not created, so the build creates it, and the ATA program creates it over the lamports.
#[test]
fn deposits_into_a_share_account_that_holds_only_lamports() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    fund(&mut setup.svm, &owner, &USDT, 250 * UNIT).unwrap();
    let share_account = ata(&owner, &JLUSDT);
    setup.svm.airdrop(&share_account, PREFUNDED_LAMPORTS).unwrap();

    let plan = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 100 * UNIT, floor: 94 * UNIT }).unwrap();
    assert_eq!(built(&plan).len(), 2);

    send(&mut setup.svm, &plan, &signers(&setup.wallets)).unwrap();
    assert!(balance(&setup.svm, &share_account).is_some_and(|shares| shares >= 94 * UNIT));
}

#[test]
fn the_deposit_is_the_instruction_of_the_sdk() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    fund(&mut setup.svm, &owner, &USDT, 100 * UNIT).unwrap();

    let plan = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 25_500_000, floor: 24_000_000 }).unwrap();
    let deposit = lending_instruction(&plan).unwrap();

    let owner_assets = base58(&ata(&owner, &USDT));
    let owner_shares = base58(&ata(&owner, &JLUSDT));
    let owner = owner.to_string();
    let (usdt, jlusdt, vault) = (USDT.to_string(), JLUSDT.to_string(), VAULT.to_string());
    let expected = named(&[
        (&owner, WRITABLE_SIGNER),
        (&owner_assets, WRITABLE),
        (&owner_shares, WRITABLE),
        (&usdt, READONLY),
        (LENDING_ADMIN, READONLY),
        (&vault, WRITABLE),
        (&jlusdt, WRITABLE),
        (TOKEN_RESERVE, WRITABLE),
        (SUPPLY_POSITION, WRITABLE),
        (RATE_MODEL, READONLY),
        (LIQUIDITY_VAULT, WRITABLE),
        (LIQUIDITY, WRITABLE),
        (LIQUIDITY_PROGRAM, READONLY),
        (REWARDS_RATE_MODEL, READONLY),
        (TOKEN_PROGRAM, READONLY),
        (ATA_PROGRAM, READONLY),
        (SYSTEM_PROGRAM, READONLY),
    ]);

    let data = [&[116, 144, 16, 97, 118, 109, 40, 119][..], &25_500_000u64.to_le_bytes(), &24_000_000u64.to_le_bytes()];

    assert_eq!(metas(deposit), expected);
    assert_eq!(deposit.data, data.concat());

    let create = built(&plan).first().unwrap();
    let rent_payer = setup.wallets.fee_payer.pubkey().to_string();
    // A recipe gives an account one role, which the deposit needs, so the create has it too.
    let expected_create = named(&[
        (&rent_payer, WRITABLE_SIGNER),
        (&owner_shares, WRITABLE),
        (&owner, WRITABLE_SIGNER),
        (&jlusdt, WRITABLE),
        (SYSTEM_PROGRAM, READONLY),
        (TOKEN_PROGRAM, READONLY),
    ]);

    assert_eq!(base58(&Address::new_from_array(create.program.0)), ATA_PROGRAM);
    assert_eq!(metas(create), expected_create);
    assert_eq!(create.data, [1]);
}

#[test]
fn the_withdrawal_is_the_instruction_of_the_sdk() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    fund(&mut setup.svm, &owner, &JLUSDT, 10 * UNIT).unwrap();

    let plan = withdraw_plan(&setup, Amounts { amount: 10 * UNIT, floor: 10_400_000 }).unwrap();
    let redeem = lending_instruction(&plan).unwrap();

    let owner_assets = base58(&ata(&owner, &USDT));
    let owner_shares = base58(&ata(&owner, &JLUSDT));
    let owner = owner.to_string();
    let (usdt, jlusdt, vault) = (USDT.to_string(), JLUSDT.to_string(), VAULT.to_string());
    let expected = named(&[
        (&owner, WRITABLE_SIGNER),
        (&owner_shares, WRITABLE),
        (&owner_assets, WRITABLE),
        (LENDING_ADMIN, READONLY),
        (&vault, WRITABLE),
        (&usdt, READONLY),
        (&jlusdt, WRITABLE),
        (TOKEN_RESERVE, WRITABLE),
        (SUPPLY_POSITION, WRITABLE),
        (RATE_MODEL, READONLY),
        (LIQUIDITY_VAULT, WRITABLE),
        (CLAIM_ACCOUNT, WRITABLE),
        (LIQUIDITY, WRITABLE),
        (LIQUIDITY_PROGRAM, READONLY),
        (REWARDS_RATE_MODEL, READONLY),
        (TOKEN_PROGRAM, READONLY),
        (ATA_PROGRAM, READONLY),
        (SYSTEM_PROGRAM, READONLY),
    ]);

    let data =
        [&[235, 189, 237, 56, 166, 180, 184, 149][..], &10_000_000u64.to_le_bytes(), &10_400_000u64.to_le_bytes()];

    assert_eq!(metas(redeem), expected);
    assert_eq!(redeem.data, data.concat());
}

#[test]
fn withdraws_shares_into_a_new_asset_account() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    let share_account = fund(&mut setup.svm, &owner, &JLUSDT, 50 * UNIT).unwrap();

    let plan = withdraw_plan(&setup, Amounts { amount: 50 * UNIT, floor: 52 * UNIT }).unwrap();

    assert_eq!(built(&plan).len(), 2);
    assert_eq!(plan.intents[0].outputs, JLUSDT.to_bytes());

    send(&mut setup.svm, &plan, &signers(&setup.wallets)).unwrap();

    let assets = balance(&setup.svm, &ata(&owner, &USDT)).unwrap();
    assert_eq!(balance(&setup.svm, &share_account), Some(0));
    assert!((52 * UNIT..54 * UNIT).contains(&assets), "{assets} asset atoms");
}

#[test]
fn withdraws_the_shares_of_a_deposit() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    let asset_account = fund(&mut setup.svm, &owner, &USDT, 100 * UNIT).unwrap();
    let deposit = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 100 * UNIT, floor: 94 * UNIT }).unwrap();
    send(&mut setup.svm, &deposit, &signers(&setup.wallets)).unwrap();
    let shares = balance(&setup.svm, &ata(&owner, &JLUSDT)).unwrap();

    let plan = withdraw_plan(&setup, Amounts { amount: shares, floor: 99 * UNIT }).unwrap();

    assert_eq!(built(&plan).len(), 2);

    send(&mut setup.svm, &plan, &signers(&setup.wallets)).unwrap();

    let assets = balance(&setup.svm, &asset_account).unwrap();
    assert!((99 * UNIT..=100 * UNIT).contains(&assets), "{assets} asset atoms");
}

/// The share account exists, and the build still creates it idempotently, so the build has the
/// same instructions whether or not someone creates the account before the transaction lands.
#[test]
fn a_deposit_into_an_existing_share_account_keeps_its_idempotent_create() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    fund(&mut setup.svm, &owner, &USDT, 100 * UNIT).unwrap();
    fund(&mut setup.svm, &owner, &JLUSDT, 0).unwrap();

    let plan = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 100 * UNIT, floor: 94 * UNIT }).unwrap();

    assert_eq!(built(&plan).len(), 2);
    send(&mut setup.svm, &plan, &signers(&setup.wallets)).unwrap();
}

/// The result is a failed simulation whose program logs name `error`.
fn fails_with(result: &Result<Plan, Failure>, error: &str) -> bool {
    match result {
        Err(Failure::Plan(PlanError::Simulation { logs, .. })) => logs.iter().any(|line| line.contains(error)),
        _ => false,
    }
}

#[test]
fn refuses_a_deposit_of_zero() {
    let mut setup = setup().unwrap();
    fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &USDT, 10 * UNIT).unwrap();

    let plan = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 0, floor: 0 });

    assert!(fails_with(&plan, "OperateAmountsNearlyZero"), "{:?}", plan.err());
}

#[test]
fn refuses_a_deposit_of_more_than_the_owner_holds() {
    let mut setup = setup().unwrap();
    fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &USDT, 10 * UNIT).unwrap();

    let plan = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 100 * UNIT, floor: 0 });

    assert!(fails_with(&plan, "insufficient funds"), "{:?}", plan.err());
}

/// A share is worth more than one asset atom, so a floor equal to the amount is never met.
#[test]
fn refuses_a_share_floor_that_the_vault_price_cannot_meet() {
    let mut setup = setup().unwrap();
    fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &USDT, 100 * UNIT).unwrap();

    let plan = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 100 * UNIT, floor: 100 * UNIT });

    assert!(fails_with(&plan, "FTokenMinAmountOut"), "{:?}", plan.err());
}

/// The other asset has a whole market of its own, so only the check of the lending program on the
/// vault can refuse it.
#[test]
fn refuses_a_vault_of_another_asset() {
    let mut setup = setup().unwrap();
    fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &JLUSDT, 100 * UNIT).unwrap();

    let liquidity = LIQUIDITY_PROGRAM.parse().unwrap();
    let no_seed: &[u8] = &[];
    let market = [
        ("f_token_mint", no_seed, LENDING_PROGRAM),
        ("reserve", no_seed, liquidity),
        ("user_supply_position", VAULT.as_ref(), liquidity),
        ("lending_rewards_rate_model", no_seed, REWARDS_PROGRAM.parse().unwrap()),
    ];

    for (name, last_seed, program) in market {
        let of_asset =
            |asset: &Address| Address::find_program_address(&[name.as_bytes(), asset.as_ref(), last_seed], &program).0;
        let account = setup.svm.get_account(&of_asset(&USDT)).unwrap();

        setup.svm.set_account(of_asset(&JLUSDT), account).unwrap();
    }

    let plan = deposit_plan(&setup, &VAULT, &JLUSDT, Amounts { amount: 100 * UNIT, floor: 0 });

    assert!(fails_with(&plan, "caused by account: lending. Error Code: ConstraintHasOne"), "{:?}", plan.err());
}

#[test]
fn refuses_a_withdrawal_of_zero_shares() {
    let mut setup = setup().unwrap();
    fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &JLUSDT, 10 * UNIT).unwrap();

    let plan = withdraw_plan(&setup, Amounts { amount: 0, floor: 0 });

    assert!(fails_with(&plan, "OperateAmountsNearlyZero"), "{:?}", plan.err());
}

#[test]
fn refuses_a_withdrawal_of_more_shares_than_the_owner_holds() {
    let mut setup = setup().unwrap();
    fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &JLUSDT, 10 * UNIT).unwrap();

    let plan = withdraw_plan(&setup, Amounts { amount: 50 * UNIT, floor: 0 });

    assert!(fails_with(&plan, "insufficient funds"), "{:?}", plan.err());
}

#[test]
fn refuses_an_asset_floor_that_the_vault_price_cannot_meet() {
    let mut setup = setup().unwrap();
    fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &JLUSDT, 50 * UNIT).unwrap();

    let plan = withdraw_plan(&setup, Amounts { amount: 50 * UNIT, floor: u64::MAX });

    assert!(fails_with(&plan, "FTokenMinAmountOut"), "{:?}", plan.err());
}

#[test]
fn a_vault_that_the_lending_program_does_not_own_fails_the_applies_hint() {
    let mut setup = setup().unwrap();
    let asset_account = fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &USDT, 100 * UNIT).unwrap();

    let plan = deposit_plan(&setup, &asset_account, &USDT, Amounts { amount: 100 * UNIT, floor: 0 });

    assert!(matches!(plan, Err(Failure::Plan(PlanError::DoesNotApply { .. }))));
}

/// The program reads `u64::MAX` as the whole balance. The owner then deposits less than the
/// message states, so the liquidity inflow refuses it.
#[test]
fn refuses_a_deposit_of_the_whole_balance_amount() {
    let mut setup = setup().unwrap();
    fund(&mut setup.svm, &setup.wallets.owner.pubkey(), &USDT, 100 * UNIT).unwrap();

    let plan = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: u64::MAX, floor: 0 });

    assert!(matches!(plan, Err(Failure::Plan(PlanError::CheckFailed(_)))), "{:?}", plan.err());
}

/// The program reads `u64::MAX` as the whole balance, which is less than the stated amount. The text
/// states the shares as a maximum, so it stays true.
#[test]
fn a_withdrawal_of_the_whole_balance_amount_burns_every_share() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    let share_account = fund(&mut setup.svm, &owner, &JLUSDT, 50 * UNIT).unwrap();

    let plan = withdraw_plan(&setup, Amounts { amount: u64::MAX, floor: 52 * UNIT }).unwrap();
    let stated = format!("withdraw at most 18446744073709.551615 of {JLUSDT} from Jupiter Lend vault {VAULT} to {owner} for at least 52 of {USDT}");
    assert!(plan.message.contains(&stated), "{}", plan.message);

    send(&mut setup.svm, &plan, &signers(&setup.wallets)).unwrap();
    assert_eq!(balance(&setup.svm, &share_account), Some(0));
    assert!(balance(&setup.svm, &ata(&owner, &USDT)).is_some_and(|assets| assets >= 52 * UNIT));
}

/// A vault that takes a loss can price a share below one asset atom. The owner can still leave at
/// the minimum that the text states.
#[test]
fn withdraws_shares_that_are_worth_less_than_one_asset_atom() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    let share_account = fund(&mut setup.svm, &owner, &JLUSDT, 50 * UNIT).unwrap();
    set_share_price(&mut setup.svm, 900_000_000_000).unwrap();

    let plan = withdraw_plan(&setup, Amounts { amount: 50 * UNIT, floor: 44 * UNIT }).unwrap();
    send(&mut setup.svm, &plan, &signers(&setup.wallets)).unwrap();

    let assets = balance(&setup.svm, &ata(&owner, &USDT)).unwrap();
    assert_eq!(balance(&setup.svm, &share_account), Some(0));
    assert!((44 * UNIT..50 * UNIT).contains(&assets), "{assets} asset atoms");
}

#[test]
fn refuses_a_deposit_and_a_withdrawal_while_the_protocol_is_locked() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    fund(&mut setup.svm, &owner, &USDT, 100 * UNIT).unwrap();
    fund(&mut setup.svm, &owner, &JLUSDT, 50 * UNIT).unwrap();
    set_status(&mut setup.svm, LIQUIDITY, LIQUIDITY_STATUS).unwrap();

    let deposit = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 100 * UNIT, floor: 0 });
    let withdrawal = withdraw_plan(&setup, Amounts { amount: 50 * UNIT, floor: 0 });

    assert!(fails_with(&deposit, "ProtocolLockdown"), "{:?}", deposit.err());
    assert!(fails_with(&withdrawal, "ProtocolLockdown"), "{:?}", withdrawal.err());
}

#[test]
fn refuses_a_deposit_and_a_withdrawal_while_the_vault_is_paused() {
    let mut setup = setup().unwrap();
    let owner = setup.wallets.owner.pubkey();
    fund(&mut setup.svm, &owner, &USDT, 100 * UNIT).unwrap();
    fund(&mut setup.svm, &owner, &JLUSDT, 50 * UNIT).unwrap();
    set_status(&mut setup.svm, SUPPLY_POSITION, SUPPLY_POSITION_STATUS).unwrap();

    let deposit = deposit_plan(&setup, &VAULT, &USDT, Amounts { amount: 100 * UNIT, floor: 0 });
    let withdrawal = withdraw_plan(&setup, Amounts { amount: 50 * UNIT, floor: 0 });

    assert!(fails_with(&deposit, "UserPaused"), "{:?}", deposit.err());
    assert!(fails_with(&withdrawal, "UserPaused"), "{:?}", withdrawal.err());
}
