//! Real programs in one `execute`, where a step spends what the step before it added. Each builder is
//! the deployed one, over the mainnet fixtures of its own crate.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::print_stdout,
    reason = "each flow measures its balances and prints what it costs"
)]

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_compiler::Catalog;
use intents_planner::Plan;
use intents_program_testing::{fixture_program, load_fixture_accounts, prepare_intents, v1_size, Documents};
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::Index;
use solana_clock::Clock;

use crate::chained::with_chain;
use crate::fixture::{Named, Organization};
use crate::intents::{catalog, intent_text, read, report};
use crate::svm::{failure, funded, lamports, send_plan, svm, units_consumed, Failure, SOL};
use crate::token::{associated_token_account, set_token_account, token_amount};

const BUILDERS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../builders");
const DEPLOY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/deploy");
pub const NATIVE: &str = "11111111111111111111111111111111";
pub const USDC: Address = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
pub const JITO_SOL: Address = Address::from_str_const("J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn");
pub const JITO_POOL: &str = "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb";
pub const SOL_USDC_POOL: &str = "Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE";
/// The epoch in which the stake pool's fixture is up to date. A stake in a later epoch also updates
/// the pool, and the two intents then name more accounts than a transaction takes.
const POOL_EPOCH: u64 = 1_226;
pub const USDC_UNIT: u64 = 1_000_000;

/// A deployed program: its address, then its crate under `builders` and the file of its fixture, or
/// its file in the deploy folder.
pub(crate) enum Deployed {
    Fixture { address: Address, builder: &'static str, file: &'static str },
    Built { address: Address, file: &'static str },
}

impl Deployed {
    pub(crate) fn add(&self, svm: &mut LiteSVM) -> Result<(), Failure> {
        let (address, bytes) = match self {
            Self::Fixture { address, builder, file } => {
                (address, fixture_program(&format!("{BUILDERS}/{builder}"), file).map_err(failure)?)
            }
            Self::Built { address, file } => {
                (address, std::fs::read(format!("{DEPLOY}/{file}")).map_err(|error| failure(error.to_string()))?)
            }
        };

        svm.add_program(*address, &bytes).map_err(|error| failure(format!("{error:?}")))
    }
}

/// Whether the state after a transaction replaces the state before it.
pub enum Kept {
    Yes,
    No,
}

pub struct Wallets {
    pub svm: LiteSVM,
    pub catalog: Catalog,
    pub fee_payer: Keypair,
    pub owner: Keypair,
}

impl Wallets {
    /// `solana.org` with each pair of an interface and an implementation published.
    fn new(programs: &[Deployed], accounts: &[&str], documents: &[(&str, &str)]) -> Result<Self, Failure> {
        let mut svm = svm()?;
        programs.iter().try_for_each(|program| program.add(&mut svm))?;

        for path in accounts {
            let fixture = std::fs::read_to_string(format!("{BUILDERS}/{path}")).map_err(|e| failure(e.to_string()))?;
            load_fixture_accounts(&mut svm, &fixture).map_err(failure)?;
        }

        let organization = Organization::create(&mut svm, "solana.org")?;
        let mut catalog = catalog(&organization);
        for (interface, implementation) in documents {
            let interface_document = read(&format!("interfaces/{interface}"))?;
            let interface_bytes = catalog.compile_interface(&interface_document).map_err(report)?.bytes.clone();
            let document = read(&format!("implementations/{implementation}"))?;
            let bytes = catalog.compile_implementation(&document).map_err(report)?.bytes.clone();
            organization.publish_approved(
                &mut svm,
                &Named { name: interface, document: &interface_bytes },
                &Named { name: implementation, document: &bytes },
            )?;
        }

        let fee_payer = funded(&mut svm, SOL)?;
        let owner = funded(&mut svm, 5 * SOL)?;

        Ok(Self { svm, catalog, fee_payer, owner })
    }

    fn documents(&self, interface: &str, implementation: &str, inputs: &str) -> Result<Documents, Failure> {
        let intent = self.catalog.compile_intent(&intent_text(interface, implementation, inputs)).map_err(report)?;

        Ok(Documents::from_compiled(intent, &self.fee_payer.pubkey()))
    }

    pub(crate) fn plan(&self, intents: &[&Documents]) -> Result<Plan, Failure> {
        prepare_intents(&self.svm, intents).map_err(|error| failure(error.to_string()))
    }

    pub fn holding(&self, mint: &Address) -> u64 {
        token_amount(&self.svm, &associated_token_account(&self.owner.pubkey(), mint)).unwrap_or(0)
    }

    fn hold(&mut self, mint: &Address, amount: u64) -> Result<(), Failure> {
        let owner = self.owner.pubkey();

        set_token_account(&mut self.svm, &associated_token_account(&owner, mint), mint, &owner, amount)
    }

    /// Sends `plan` and prints what it costs. The heap is the smallest frame that the plan lands with.
    pub fn send(&mut self, name: &str, plan: &Plan, kept: Kept) -> Result<(), Failure> {
        let signers = [&self.fee_payer, &self.owner];
        let heap = (32..=256).step_by(8).map(|kilobytes| kilobytes * 1024).find(|heap_size| {
            let mut limited = plan.clone();
            limited.transaction.budget.heap_size = *heap_size;

            send_plan(&mut self.svm.clone(), &limited, &signers).is_ok()
        });
        let mut after = self.svm.clone();
        let sent = send_plan(&mut after, plan, &signers)?;
        println!(
            "{name}: {} bytes, {} accounts, {} CU, {} KB heap",
            v1_size(&plan.transaction).map_err(failure)?,
            plan.transaction.accounts().len(),
            units_consumed(&sent.logs, &registry::ID).unwrap_or_default(),
            heap.unwrap_or_default() / 1024,
        );

        if matches!(kept, Kept::Yes) {
            self.svm = after;
        }

        Ok(())
    }
}

/// Input `input` of the second step reads measured output `output` of the first.
pub(crate) fn from_first(input: u8, output: u8) -> ChainedInputV1 {
    ChainedInputV1 { input: Index::new(input), step: Index::new(0), output: Index::new(output) }
}

pub(crate) const ORCA_BUILDER: Deployed = Deployed::Built {
    address: Address::from_str_const("WhrfN9jPK87HKgvgGpNVwykWTXcwXDAnYtgZZCbSv3U"),
    file: "orca_builder.so",
};
pub(crate) const WHIRLPOOLS: Deployed = Deployed::Fixture {
    address: Address::from_str_const("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc"),
    builder: "orca-builder",
    file: "whirlpool.so",
};
pub(crate) const STAKE_BUILDER: Deployed = Deployed::Built {
    address: Address::from_str_const("StakvrG4XjXkQ9GQYVstZNXQ6fA3eHtJQ4CrrfmzjiA"),
    file: "stake_builder.so",
};
pub(crate) const STAKE_POOL: Deployed = Deployed::Fixture {
    address: Address::from_str_const("SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy"),
    builder: "stake-builder",
    file: "stake_pool.so",
};
pub(crate) const STAKE: Deployed = Deployed::Fixture {
    address: Address::from_str_const("Stake11111111111111111111111111111111111111"),
    builder: "stake-builder",
    file: "stake.so",
};

const SWAP_AND_STAKE: [Deployed; 5] = [ORCA_BUILDER, STAKE_BUILDER, WHIRLPOOLS, STAKE_POOL, STAKE];

/// An owner with 100 USDC, who swaps it for SOL.
pub fn swapping_owner() -> Result<Wallets, Failure> {
    let accounts = [
        "orca-builder/fixtures/accounts.json",
        "orca-builder/fixtures/sol-accounts.json",
        "stake-builder/fixtures/pool-accounts.json",
    ];
    let documents = [
        ("token.swap", "orca.whirlpools.swap.toSol"),
        ("stake.liquid", "splStakePool.liquid"),
        ("token.transfer", "system.token.transfer"),
    ];
    let mut wallets = Wallets::new(&SWAP_AND_STAKE, &accounts, &documents)?;
    let mut clock: Clock = wallets.svm.get_sysvar();
    clock.epoch = POOL_EPOCH;
    wallets.svm.set_sysvar(&clock);
    wallets.hold(&USDC, 100 * USDC_UNIT)?;

    Ok(wallets)
}

pub(crate) fn swap(wallets: &Wallets, min_out: u64) -> Result<Documents, Failure> {
    swap_of(wallets, 100 * USDC_UNIT, min_out)
}

/// A swap of `amount` USDC for SOL.
pub(crate) fn swap_of(wallets: &Wallets, amount: u64, min_out: u64) -> Result<Documents, Failure> {
    let inputs = format!(
        r#"{{ "owner": "{}", "sell": "{USDC}", "buy": "{NATIVE}", "amount": "{amount}", "minOut": "{min_out}",
              "pool": "{SOL_USDC_POOL}" }}"#,
        wallets.owner.pubkey(),
    );

    wallets.documents("token.swap", "orca.whirlpools.swap.toSol", &inputs)
}

/// A transfer of `lamports` from the owner to `to`.
pub(crate) fn sol_transfer(wallets: &Wallets, to: &Address, lamports: u64) -> Result<Documents, Failure> {
    let inputs = format!(
        r#"{{ "from": "{}", "to": "{to}", "mint": "{NATIVE}", "amount": "{lamports}" }}"#,
        wallets.owner.pubkey(),
    );

    wallets.documents("token.transfer", "system.token.transfer", &inputs)
}

pub(crate) fn stake(wallets: &Wallets, amount: u64) -> Result<Documents, Failure> {
    let inputs = format!(
        r#"{{ "owner": "{}", "pool": "{JITO_POOL}", "amount": "{amount}", "minOut": "1" }}"#,
        wallets.owner.pubkey(),
    );

    wallets.documents("stake.liquid", "splStakePool.liquid", &inputs)
}

/// The SOL that the swap alone adds to the owner.
pub fn swapped_alone(wallets: &Wallets, min_out: u64) -> Result<u64, Failure> {
    let plan = wallets.plan(&[&swap(wallets, min_out)?])?;
    let mut svm = wallets.svm.clone();
    let before = lamports(&svm, &wallets.owner.pubkey());
    send_plan(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner])?;

    Ok(lamports(&svm, &wallets.owner.pubkey()) - before)
}

/// The JitoSOL that a stake of `amount` alone gives.
pub fn staked_alone(wallets: &Wallets, amount: u64) -> Result<u64, Failure> {
    let mut svm = wallets.svm.clone();
    let plan = wallets.plan(&[&stake(wallets, amount)?])?;
    send_plan(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner])?;

    let account = associated_token_account(&wallets.owner.pubkey(), &JITO_SOL);
    token_amount(&svm, &account).ok_or_else(|| failure("no JitoSOL".into()))
}

pub const MIN_SWAPPED: u64 = 10_000_000;

/// The stake takes every lamport that the swap added, which is more than the swap ensures. The SOL
/// that the owner held before does not move.
#[test]
fn a_stake_spends_what_the_swap_received() {
    let mut wallets = swapping_owner().unwrap();
    let received = swapped_alone(&wallets, MIN_SWAPPED).unwrap();
    assert!(received > MIN_SWAPPED, "{received}");
    let expected = staked_alone(&wallets, received).unwrap();
    let intents = [&swap(&wallets, MIN_SWAPPED).unwrap(), &stake(&wallets, MIN_SWAPPED).unwrap()];
    let plan = wallets.plan(&intents).unwrap();
    let before = lamports(&wallets.svm, &wallets.owner.pubkey());

    wallets.send("swap then stake, at the minimum", &plan, Kept::No).unwrap();
    wallets.send("swap then stake", &with_chain(&plan, 1, &[from_first(2, 0)]).unwrap(), Kept::Yes).unwrap();

    assert_eq!(lamports(&wallets.svm, &wallets.owner.pubkey()), before);
    assert_eq!(wallets.holding(&JITO_SOL), expected);
}

#[test]
fn a_transfer_sends_what_the_swap_received() {
    let mut wallets = swapping_owner().unwrap();
    let received = swapped_alone(&wallets, MIN_SWAPPED).unwrap();
    let receiver = Address::new_unique();
    let inputs = format!(
        r#"{{ "from": "{}", "to": "{receiver}", "mint": "{NATIVE}", "amount": "{MIN_SWAPPED}" }}"#,
        wallets.owner.pubkey(),
    );
    let transfer = wallets.documents("token.transfer", "system.token.transfer", &inputs).unwrap();
    let plan = wallets.plan(&[&swap(&wallets, MIN_SWAPPED).unwrap(), &transfer]).unwrap();
    let before = lamports(&wallets.svm, &wallets.owner.pubkey());

    wallets.send("swap then transfer", &with_chain(&plan, 1, &[from_first(3, 0)]).unwrap(), Kept::Yes).unwrap();

    assert_eq!(lamports(&wallets.svm, &wallets.owner.pubkey()), before);
    assert_eq!(lamports(&wallets.svm, &receiver), received);
}

const VAULT: &str = "HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E";
const VAULT_SHARES: Address = Address::from_str_const("7D8C5pDFxug58L9zkwK7bCiDg4kD4AygzbcZUmf5usHS");

const VAULT_PROGRAMS: [Deployed; 3] = [
    Deployed::Built {
        address: Address::from_str_const("Kmno87sLqfeVMMXmcvcGcj2HeMk9BvjqDj7D2zjohdu"),
        file: "kamino_builder.so",
    },
    Deployed::Fixture {
        address: Address::from_str_const("KvauGMspG5k6rtzrqqn7WNn3oZdyKqLKwK2XWQ8FLjd"),
        builder: "kamino-builder",
        file: "kvault.so",
    },
    Deployed::Fixture {
        address: Address::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"),
        builder: "kamino-builder",
        file: "klend.so",
    },
];

const VAULT_SHARES_HELD: u64 = 50 * USDC_UNIT;
const USDC_HELD: u64 = 7 * USDC_UNIT;

/// An owner with 50 shares of the USDC vault and 7 USDC, and the withdrawal of every share.
pub(crate) struct VaultOwner {
    pub(crate) wallets: Wallets,
    withdrawal: Documents,
}

impl VaultOwner {
    pub(crate) fn new() -> Result<Self, Failure> {
        let documents = [("vault.withdraw", "kamino.vault.withdraw"), ("vault.deposit", "kamino.vault.deposit")];
        let mut wallets = Wallets::new(&VAULT_PROGRAMS, &["kamino-builder/fixtures/accounts.json"], &documents)?;
        wallets.hold(&VAULT_SHARES, VAULT_SHARES_HELD)?;
        wallets.hold(&USDC, USDC_HELD)?;
        let withdrawal = format!(
            r#"{{ {}, "shares": "{VAULT_SHARES_HELD}", "minAmount": "{VAULT_SHARES_HELD}" }}"#,
            vault(&wallets)
        );
        let withdrawal = wallets.documents("vault.withdraw", "kamino.vault.withdraw", &withdrawal)?;

        Ok(Self { wallets, withdrawal })
    }

    /// A withdrawal of `shares` shares.
    pub(crate) fn withdrawal_of(&self, shares: u64) -> Result<Documents, Failure> {
        let inputs = format!(r#"{{ {}, "shares": "{shares}", "minAmount": "1" }}"#, vault(&self.wallets));

        self.wallets.documents("vault.withdraw", "kamino.vault.withdraw", &inputs)
    }

    fn deposit(&self, amount: u64) -> Result<Documents, Failure> {
        let inputs = format!(r#"{{ {}, "amount": "{amount}", "minShares": "1" }}"#, vault(&self.wallets));

        self.wallets.documents("vault.deposit", "kamino.vault.deposit", &inputs)
    }

    /// The withdrawal, then a deposit of what the withdrawal paid.
    pub(crate) fn withdraw_then_deposit(&self) -> Result<Plan, Failure> {
        let plan = self.wallets.plan(&[&self.withdrawal, &self.deposit(VAULT_SHARES_HELD)?])?;

        with_chain(&plan, 1, &[from_first(3, 1)])
    }
}

fn vault(wallets: &Wallets) -> String {
    format!(r#""owner": "{}", "vault": "{VAULT}", "asset": "{USDC}""#, wallets.owner.pubkey())
}

/// The two flows end in the same state: a deposit that reads what the withdrawal paid, and a deposit
/// that states it after the withdrawal landed. The USDC that the owner held before does not move.
#[test]
fn a_deposit_spends_what_the_withdrawal_paid() {
    let mut owner = VaultOwner::new().unwrap();
    let chained = owner.withdraw_then_deposit().unwrap();
    let before = owner.wallets.svm.clone();

    let withdrawal = owner.wallets.plan(&[&owner.withdrawal]).unwrap();
    owner.wallets.send("vault withdrawal", &withdrawal, Kept::Yes).unwrap();
    let paid = owner.wallets.holding(&USDC) - USDC_HELD;
    assert!(paid > VAULT_SHARES_HELD, "{paid}");
    let deposit = owner.wallets.plan(&[&owner.deposit(paid).unwrap()]).unwrap();
    owner.wallets.send("vault deposit", &deposit, Kept::Yes).unwrap();
    let expected = [owner.wallets.holding(&USDC), owner.wallets.holding(&VAULT_SHARES)];

    owner.wallets.svm = before;
    owner.wallets.send("vault withdrawal then deposit", &chained, Kept::Yes).unwrap();

    assert_eq!([owner.wallets.holding(&USDC), owner.wallets.holding(&VAULT_SHARES)], expected);
    assert!(owner.wallets.holding(&USDC) - USDC_HELD <= 1);
}
