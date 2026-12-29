//! `solana.org/bpf.program.upgrade` against the upgradeable loader in LiteSVM. The loader sends the
//! buffer's lamports to `spill`, so the builder takes only the authority as the spill.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::PlanError;
use intents_program_testing::{prepare, send, Documents};
use solana_address::Address;

const PROGRAM_BUILDER: &[u8] = include_bytes!("../../../target/deploy/program_builder.so");
const OLD_EXECUTABLE: &[u8] = include_bytes!("../../../target/deploy/test_builder.so");
const NEW_EXECUTABLE: &[u8] = include_bytes!("../../../target/deploy/test_transfer_hook.so");
const LOADER: Address = Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");
const INTERFACE: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/program/upgrade.json");
const IMPLEMENTATION: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/bpf/program/upgrade.json");
const SOL: u64 = 1_000_000_000;

struct Setup {
    svm: LiteSVM,
    authority: Keypair,
    program: Address,
    buffer: Address,
}

/// A program whose upgrade authority is `authority`, and a buffer of a new executable that the
/// authority holds. The loader upgrades no program in the slot that deployed it.
fn setup() -> Result<Setup, String> {
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(program_builder::ID, PROGRAM_BUILDER).map_err(debug)?;
    let authority = Keypair::new();
    svm.airdrop(&authority.pubkey(), SOL).map_err(debug)?;

    let program = Address::new_unique();
    svm.add_program(program, OLD_EXECUTABLE).map_err(debug)?;
    let (program_data, _) = Address::find_program_address(&[program.as_ref()], &LOADER);
    let mut data_account = svm.get_account(&program_data).ok_or("no program data")?;
    let Some([tag, key @ ..]) = data_account.data.get_mut(12..45) else {
        return Err("the program data is too short".into());
    };
    *tag = 1;
    key.copy_from_slice(authority.pubkey().as_ref());
    svm.set_account(program_data, data_account).map_err(debug)?;

    let buffer = Address::new_unique();
    let data = [&1u32.to_le_bytes()[..], &[1], authority.pubkey().as_ref(), NEW_EXECUTABLE].concat();
    let account = solana_account::Account {
        lamports: svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: LOADER,
        executable: false,
        rent_epoch: 0,
    };
    svm.set_account(buffer, account).map_err(debug)?;
    svm.warp_to_slot(100);

    Ok(Setup { svm, authority, program, buffer })
}

/// The intent with `implementation`, which takes the authority as the spill unless a test changes it.
fn documents(setup: &Setup, implementation: &str) -> Result<Documents, String> {
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/program.upgrade@^2",
  "implementation": "solana.org/bpf.program.upgrade@^2",
  "inputs": {{ "authority": "{}", "program": "{}", "buffer": "{}" }}
}}"#,
        setup.authority.pubkey(),
        setup.program,
        setup.buffer,
    );

    Documents::compile(&[INTERFACE], &[implementation], &intent, &setup.authority.pubkey()).map(Documents::built_only)
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}

/// The implementation takes the authority as the spill. An implementation that takes another key
/// would send the buffer's lamports where the signer cannot see, so the address constraint of the spill
/// refuses it with `ConstraintAddress`.
#[test]
fn the_builder_refuses_a_spill_other_than_the_authority() {
    let setup = setup().unwrap();
    let elsewhere = Address::new_unique();
    let implementation = IMPLEMENTATION.replacen(
        r#""name": "spill",
        "address": "{inputs.authority}""#,
        &format!(
            r#""name": "spill",
        "address": "{elsewhere}""#
        ),
        1,
    );

    let refused = prepare(&setup.svm, &documents(&setup, &implementation).unwrap());

    assert!(
        matches!(&refused, Err(PlanError::Simulation { error, .. }) if error.contains("Custom(2012)")),
        "{refused:?}"
    );
}

#[test]
fn the_buffer_lamports_return_to_the_authority() {
    let mut setup = setup().unwrap();
    let authority = setup.authority.pubkey();
    let buffer_lamports = setup.svm.get_balance(&setup.buffer).unwrap();
    let before = setup.svm.get_balance(&authority).unwrap();

    let plan = prepare(&setup.svm, &documents(&setup, IMPLEMENTATION).unwrap()).unwrap();
    let landed = send(&mut setup.svm, &plan, &[&setup.authority]).unwrap();

    assert_eq!(setup.svm.get_balance(&authority), Some(before + buffer_lamports - landed.fee));
}
