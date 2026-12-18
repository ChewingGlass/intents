//! The lamports that each relayed Vector shape takes from the relayer that pays its fee. The
//! relayer's net loss is the network fee less the relay fee: `end_intent` returns the rent of the
//! intent scratch account in the same transaction. Kora's `max_allowed_lamports` counts more: the
//! fee and each System transfer or create that the fee payer funds, with no credit for that return.
//! Each measured count must stay under [`KORA_CAP`], which `devnet/kora.toml` sets. A token
//! transfer is not measured: its recipe names the rent payer in an associated token account
//! create, so the gateway refuses it.

use intents_check_call::relay_payer::vector_fee;
use intents_planner::Transaction;
use intents_program_testing::system_outflow;

use super::host::{programs, relayed, send_decoded};
use super::*;

const KORA_CAP: u64 = 154_000_000;
const RELAY_FEE: u64 = 1_000_000;
const RENT_SYSVAR: Address = Address::from_str_const("SysvarRent111111111111111111111111111111111");

/// What one relayed transaction cost its relayer.
#[derive(Debug)]
struct Measured {
    /// The relayer's lamports before, less its lamports after. The relay fee can make it negative.
    spent: i128,
    fee: u64,
    /// The fee and each System transfer or create that the relayer funded, as Kora counts them.
    kora_count: u64,
}

/// Sends `transaction` with the setup's payer as its fee payer, after the gateway's checks.
fn relay(setup: &mut Setup, transaction: &Transaction) -> Result<Measured, Failure> {
    let relayer = setup.payer.pubkey();
    let quoted =
        vector_fee(transaction, programs(setup), &spec_address(&relayer)).map_err(|error| failure(error.into()))?;
    if quoted != RELAY_FEE {
        return Err(failure(format!("the relay pays {quoted} lamports")));
    }

    let before = lamports(&setup.svm, &relayer);
    let landed = send_decoded(setup, transaction)?;
    let outflow = system_outflow(transaction, &landed, &spec_address(&relayer)).map_err(failure)?;
    let overflow = || failure("the lamports overflow".to_owned());

    Ok(Measured {
        spent: i128::from(before).checked_sub(i128::from(lamports(&setup.svm, &relayer))).ok_or_else(overflow)?,
        fee: landed.fee,
        kora_count: landed.fee.checked_add(outflow).ok_or_else(overflow)?,
    })
}

/// Sets the Rent sysvar to 6,960 lamports a byte, the most that a cluster charges. LiteSVM starts
/// at a lower step of SIMD-0437, and a cluster where that step is not active charges more.
fn charge_the_highest_rent(svm: &mut LiteSVM) -> Result<(), Failure> {
    let mut rent = svm.get_account(&RENT_SYSVAR).ok_or_else(|| failure("no rent sysvar".to_owned()))?;
    let price = rent.data.get_mut(..8).ok_or_else(|| failure("a short rent sysvar".to_owned()))?;
    price.copy_from_slice(&6_960u64.to_le_bytes());

    svm.set_account(RENT_SYSVAR, rent).map_err(|error| failure(format!("{error:?}")))
}

fn sol_send() -> Result<Measured, Failure> {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER)?;
    charge_the_highest_rent(&mut setup.svm)?;
    let wallet = setup.wallet.system_address();
    setup.svm.airdrop(&wallet, 3 * SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;
    let plan = setup.paid_plan("system.token.transfer", wallet, Address::default(), SOL, NonZeroU64::new(RELAY_FEE))?;
    let transaction = relayed(&setup, &plan)?;

    relay(&mut setup, &transaction)
}

#[test]
#[allow(clippy::print_stdout, reason = "the test reports the count that each shape needs")]
fn each_relayed_shape_costs_the_relayer_only_its_fee() {
    let cases = [("SOL send", sol_send().unwrap())];

    for (shape, cost) in &cases {
        println!("MEASURE relay {shape}: {cost:?}");
        assert_eq!(cost.spent, i128::from(cost.fee) - i128::from(RELAY_FEE), "{shape}");
        assert!(cost.kora_count <= KORA_CAP, "{shape} counts {} lamports", cost.kora_count);
    }
}
