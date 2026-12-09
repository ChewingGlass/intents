//! The planner and the check client write `verify_intent`, `check_intent`, `assert_intent` and the
//! bunker's `execute_compact`, which the programs do not have. [`current`] writes each one as the
//! instruction that replaced it: `begin_intent`, `begin_inner_intent`, `end_intent` and `execute`.
//! Every transaction that this crate sends or simulates goes through it, so the tests run against
//! the programs with the plans that the planner makes.

use sdp_intents_bunker_wire::{expand_references, reference_accounts};
use sdp_intents_planner::{AccountMeta, Instruction, Transaction};
use sdp_intents_registry_client::{find_program_address, instruction_discriminator, snapshot_address};
use sdp_intents_spec::scratch::INTENT_SCRATCH_SEED;
use sdp_intents_spec::verify_args::{SnapshotPlace, SEGMENT_LAYOUT_LEN};
use sdp_intents_spec::{AccountRole, Address, ASSERT_INTENT, END_INTENT, REGISTRY_PROGRAM};

const BUNKER_PROGRAM: Address = sdp_intents_bunker_text::BUNKER_PROGRAM;
const SYSTEM_PROGRAM: Address = Address([0; 32]);
/// The scratch account's place among the accounts of `begin_intent` and of `begin_inner_intent`.
const BEGIN_SCRATCH: usize = 7;
const INNER_SCRATCH: usize = 6;
/// The bunker's bunker, vault, registry and wallet lookup before the remaining accounts.
const EXECUTE_FIXED: usize = 4;
/// The registry's `UncheckedOutputs::Allowed`.
const UNCHECKED_OUTPUTS_ALLOWED: u8 = 0;
const LAYOUT_PLACE: usize = 10;

/// `transaction` with each instruction of an old endpoint written as its replacement.
pub fn current(transaction: &Transaction) -> Transaction {
    Transaction { instructions: transaction.instructions.iter().map(instruction).collect(), ..transaction.clone() }
}

/// `instruction` written as its replacement, or as it is. Only the guard snapshot of the payer
/// moves to the payer's scratch account, so an instruction that names another account there stays
/// as the test wrote it.
pub fn instruction(instruction: &Instruction) -> Instruction {
    let starts = |name: &str| instruction.data.starts_with(&instruction_discriminator(name));
    let converted = match instruction.program {
        REGISTRY_PROGRAM if starts("verify_intent") => begin_intent(instruction),
        REGISTRY_PROGRAM if instruction.data == ASSERT_INTENT => end_intent(instruction),
        REGISTRY_PROGRAM
            if ["check_intent", "check_intent_message", "check_intent_digest"].iter().any(|n| starts(n)) =>
        {
            begin_inner_intent(instruction)
        }
        BUNKER_PROGRAM if starts("execute_compact_with_fee") => execute(instruction, true),
        BUNKER_PROGRAM if starts("execute_compact") => execute(instruction, false),
        _ => None,
    };

    converted.unwrap_or_else(|| instruction.clone())
}

fn scratch(payer: &Address) -> Option<Address> {
    find_program_address(&[INTENT_SCRATCH_SEED, &payer.0], &REGISTRY_PROGRAM).ok()
}

/// Moves `meta` from the guard snapshot of `payer` to its scratch account.
fn move_snapshot(meta: &mut AccountMeta, payer: &Address) -> Option<()> {
    if meta.address == snapshot_address(payer).ok()? {
        meta.address = scratch(payer)?;
    }

    Some(())
}

fn renamed(data: &[u8], name: &str) -> Vec<u8> {
    [&instruction_discriminator(name)[..], data.get(8..).unwrap_or_default()].concat()
}

fn begin_intent(instruction: &Instruction) -> Option<Instruction> {
    let mut accounts = instruction.accounts.clone();
    let fee_payer = accounts.get(1)?.address;
    move_snapshot(accounts.get_mut(BEGIN_SCRATCH)?, &fee_payer)?;

    Some(Instruction { program: REGISTRY_PROGRAM, accounts, data: renamed(&instruction.data, "begin_intent") })
}

fn end_intent(instruction: &Instruction) -> Option<Instruction> {
    let mut accounts = instruction.accounts.clone();
    let payer = accounts.first()?.address;
    move_snapshot(accounts.get_mut(1)?, &payer)?;

    Some(Instruction { program: REGISTRY_PROGRAM, accounts, data: END_INTENT.to_vec() })
}

/// The offset of the layout's place byte after `vectors` borsh vectors from `start`.
fn place_at(data: &[u8], start: usize, vectors: usize) -> Option<usize> {
    let after_vectors = (0..vectors).try_fold(start, |at, _| {
        let len = u32::from_le_bytes(*data.get(at..)?.first_chunk::<4>()?);
        at.checked_add(4)?.checked_add(usize::try_from(len).ok()?)
    })?;

    after_vectors.checked_add(LAYOUT_PLACE).filter(|at| at.checked_add(SEGMENT_LAYOUT_LEN).is_some())
}

/// The check's accounts with the scratch account and the System program at their places, and the
/// place byte as a flag. `place` is the byte that the check client wrote.
fn inner_accounts(accounts: &[AccountMeta], place: SnapshotPlace) -> Option<Vec<AccountMeta>> {
    let fee_payer = accounts.first()?.address;
    let scratch = AccountMeta { address: scratch(&fee_payer)?, role: AccountRole::Writable };
    let system = AccountMeta { address: SYSTEM_PROGRAM, role: AccountRole::Readonly };
    let mut accounts = accounts.to_vec();

    match place {
        SnapshotPlace::Account => move_snapshot(accounts.get_mut(INNER_SCRATCH)?, &fee_payer)?,
        SnapshotPlace::Off | SnapshotPlace::Returned => {
            accounts.splice(INNER_SCRATCH..INNER_SCRATCH, [scratch, system]);
        }
    }

    Some(accounts)
}

fn flag(place: SnapshotPlace) -> u8 {
    match place {
        SnapshotPlace::Off => 0,
        SnapshotPlace::Account | SnapshotPlace::Returned => 1,
    }
}

fn begin_inner_intent(instruction: &Instruction) -> Option<Instruction> {
    let mut data = renamed(&instruction.data, "begin_inner_intent");
    let at = place_at(&data, 8, 4)?;
    let place = SnapshotPlace::from_byte(*data.get(at)?)?;
    *data.get_mut(at)? = flag(place);
    data.push(UNCHECKED_OUTPUTS_ALLOWED);

    Some(Instruction { program: REGISTRY_PROGRAM, accounts: inner_accounts(&instruction.accounts, place)?, data })
}

/// The bunker's `execute`: the optional relay fee first, and the invocation's check with the
/// scratch account. The owner's key account follows the fixed accounts, and an Ed25519 owner passes
/// the bunker program in its place. A paid execute names the payment's accounts before the check's:
/// the recipient and the mint, then three token accounts for a token fee.
fn execute(instruction: &Instruction, paid: bool) -> Option<Instruction> {
    let (fee, rest) = match paid {
        true => {
            let amount = instruction.data.get(8..16)?;
            ([&[1][..], amount].concat(), instruction.data.get(16..)?)
        }
        false => (vec![0], instruction.data.get(8..)?),
    };
    let payment_len = match paid {
        false => 0,
        true if instruction.accounts.get(EXECUTE_FIXED.checked_add(1)?)?.address == SYSTEM_PROGRAM => 2,
        true => 5,
    };
    let check_start = EXECUTE_FIXED.checked_add(payment_len)?;
    let (head, check) = instruction.accounts.split_at_checked(check_start)?;

    let (invocation_len, rest) = rest.split_first_chunk::<4>()?;
    let (invocation, after) = rest.split_at_checked(usize::try_from(u32::from_le_bytes(*invocation_len)).ok()?)?;
    let addresses: Vec<Address> = check.iter().map(|meta| meta.address).collect();
    let mut raw = expand_references(invocation, &addresses).ok()?;
    let tail_len = usize::from(u16::from_le_bytes(*raw.first_chunk::<2>()?));
    let at = place_at(&raw, tail_len.checked_add(2)?, 3)?;
    let place = SnapshotPlace::from_byte(*raw.get(at)?)?;
    *raw.get_mut(at)? = flag(place);

    let check = inner_accounts(check, place)?;
    let addresses: Vec<Address> = check.iter().map(|meta| meta.address).collect();
    let invocation = reference_accounts(&raw, &addresses).ok()?;
    let invocation_len = u32::try_from(invocation.len()).ok()?.to_le_bytes();
    let data = [&instruction_discriminator("execute")[..], &fee, &invocation_len, &invocation, after].concat();
    let (fixed, payment) = head.split_at_checked(EXECUTE_FIXED)?;
    let no_owner_key = AccountMeta { address: BUNKER_PROGRAM, role: AccountRole::Readonly };
    let accounts = fixed.iter().copied().chain([no_owner_key]).chain(payment.iter().copied()).chain(check).collect();

    Some(Instruction { program: BUNKER_PROGRAM, accounts, data })
}
