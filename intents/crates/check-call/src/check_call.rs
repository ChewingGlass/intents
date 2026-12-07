//! A plan's one intent as the registry's `check_intent` or `check_intent_message` call, for a
//! program that runs the intent's instructions by CPI (`DESIGN.md`, 4.7). The plan's
//! `verify_intent` already holds every argument, so the call is that instruction's data and
//! accounts, with the segment's instructions passed as data
//! (`sdp_intents_spec::builder::IndexedInstructions`). `sdp_intents_spec::verify_args` reads the
//! arguments.
//!
//! `check_intent` takes no flow context, so a step of a flow has no call. [`CheckablePlan`] refuses
//! one before any text reaches a signer, because the registry would refuse the call after.

use sdp_intents_planner::{
    AccountMeta, IndexedInstructionsWriter, Instruction, Plan, PlannedLabels, SignerInput, SignerRole,
};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::verify_args::{SnapshotPlace, VerifyArgsView};
use sdp_intents_spec::{AccountRole, Address};

use crate::bunker::{meta, vec_bytes};
use crate::text;

/// `verify_intent`'s instructions sysvar, fee payer, rent payer, two indexes, and two versions, then
/// the guard snapshot and the System program.
const VERIFY_CHECK_ACCOUNTS: usize = 7;
const VERIFY_FIXED_ACCOUNTS: usize = 9;
/// The most return data that a program can set, which holds the guards a check returns.
const MAX_RETURN_DATA: usize = 1_024;

/// A plan of one intent that is not a step of a flow, with its `verify_intent` and arguments.
pub struct CheckablePlan<'p> {
    plan: &'p Plan,
    intent: &'p sdp_intents_planner::PlannedIntent,
    position: usize,
    arguments: VerifyArgsView<'p>,
}

impl<'p> CheckablePlan<'p> {
    pub fn new(plan: &'p Plan) -> Result<Self, String> {
        let [intent] = plan.intents.as_slice() else { return Err("the plan holds one intent".to_owned()) };
        let position = intent.verify.ok_or("the intent keeps no verify_intent")?;
        let verify = plan.transaction.instructions.get(position).ok_or("no verify_intent")?;
        let arguments = VerifyArgsView::parse(&verify.data).map_err(text)?;

        if arguments.is_flow_step() {
            return Err("a step of a flow has no check call, because check_intent takes no flow context".to_owned());
        }

        Ok(Self { plan, intent, position, arguments })
    }
}

/// The registry instruction that checks the intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckInstruction {
    CheckIntent,
    /// `check_intent`, then the intent's part of the message as the return data.
    CheckIntentMessage,
    /// `check_intent`, then the SHA-256 of the intent's part of the message as the return data.
    CheckIntentDigest,
}

impl CheckInstruction {
    fn name(self) -> &'static str {
        match self {
            Self::CheckIntent => "check_intent",
            Self::CheckIntentMessage => "check_intent_message",
            Self::CheckIntentDigest => "check_intent_digest",
        }
    }
}

/// The call's data and accounts. The fee payer and the new signers sign it, and `extra` ends the
/// accounts, such as the mints and the organization that `check_intent_message` renders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckCall {
    pub data: Vec<u8>,
    pub accounts: Vec<AccountMeta>,
    pub expires_at: u64,
    pub rent_cap_lamports: u64,
    pub new_signers: Vec<NewSigner>,
    /// Where the check puts the guards. `Account` adds the snapshot account and the System program,
    /// because the guards and the check's own return data exceed the 1,024 bytes of return data.
    pub guards: SnapshotPlace,
}

/// A signer input other than the PDA. Its key signs the outer transaction, so the account it names
/// must be new: the caller generated the key for this request alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSigner {
    pub address: Address,
    /// The interface input that names it.
    pub input: String,
}

impl CheckCall {
    /// `pda` is the signer input that the calling program signs for by seeds. Every other signer
    /// input comes from the intent's interface, never from the built instructions' signer flags, and
    /// must name an account that held no lamports and no data when the plan simulated.
    pub fn from_plan(
        plan: &Plan,
        instruction: CheckInstruction,
        extra: &[Address],
        pda: &Address,
    ) -> Result<Self, String> {
        let CheckablePlan { plan, intent, position, arguments } = CheckablePlan::new(plan)?;
        let new_signers = new_signers(&intent.signer_inputs, pda, &plan.transaction.fee_payer)?;

        if plan.signatures.iter().any(|signature| matches!(signature.role, SignerRole::Builder | SignerRole::Provider))
        {
            return Err(
                "a builder's or a provider's signer has no key here: a new account that signs is a signer input"
                    .to_owned(),
            );
        }

        let instructions = &plan.transaction.instructions;
        let verify = instructions.get(position).ok_or("no verify_intent")?;

        let payload = payload_len(instruction, intent);
        let place = snapshot_place(arguments.layout.snapshot_place(), intent.guards_len, payload);
        let fixed_end = match place {
            SnapshotPlace::Account => VERIFY_FIXED_ACCOUNTS,
            SnapshotPlace::Off | SnapshotPlace::Returned => VERIFY_CHECK_ACCOUNTS,
        };
        let fixed = verify.accounts.get(1..fixed_end).ok_or("verify_intent has too few accounts")?;
        let tail = verify.accounts.get(VERIFY_FIXED_ACCOUNTS..).ok_or("verify_intent has too few accounts")?;
        let witnesses = arguments.witness_accounts().map_err(text)?;
        let witness_start = tail.len().checked_sub(witnesses).ok_or("the witnesses are wrong")?;
        let (tail, witness_accounts) = tail.split_at(witness_start);
        let guarded = usize::from(arguments.layout.guarded());
        let chain_len = tail.len().checked_sub(guarded).ok_or("the guarded count is wrong")?;
        let built = built_span(&arguments, position)?;
        let segment = instructions.get(built).ok_or("the segment is past the transaction")?;

        let addresses = tail.iter().map(|meta| meta.address).collect();
        let indexed = IndexedInstructionsWriter::new(addresses, segment.iter()).map_err(text)?;

        let data = check_data(instruction, &arguments, place, chain_len, &indexed, intent.labels.as_ref())?;

        let fee_payer = plan.transaction.fee_payer;
        let snapshot = sdp_intents_registry_client::snapshot_address(&fee_payer).map_err(text)?;
        let named = fixed.iter().map(|meta| meta.address).chain(indexed.addresses.iter().copied());
        let named: Vec<Address> = named.collect();
        let signs = |address: &Address| *address == fee_payer || new_signers.iter().any(|new| new.address == *address);
        let unnamed_signers = new_signers.iter().map(|new| new.address).filter(|address| !named.contains(address));
        let extra = extra.iter().copied().chain(unnamed_signers).fold(Vec::new(), |mut unique, address| {
            if !named.contains(&address) && !unique.contains(&address) {
                unique.push(address);
            }

            unique
        });
        let accounts = named
            .into_iter()
            .map(|address| {
                let writable = role_in(segment, &address).writable() || address == fee_payer || address == snapshot;

                meta(address, role(writable, signs(&address)))
            })
            .chain(extra.into_iter().map(|address| meta(address, role(false, signs(&address)))))
            .chain(witness_accounts.iter().map(|witness| meta(witness.address, AccountRole::Readonly)))
            .collect::<Vec<_>>();

        if accounts.first().map(|meta| meta.address) != Some(fee_payer) {
            return Err("the plan's fee payer is not the check's".to_owned());
        }

        Ok(Self {
            data,
            accounts,
            expires_at: arguments.layout.expires_at(),
            rent_cap_lamports: arguments.layout.rent_cap_lamports(),
            new_signers,
            guards: place,
        })
    }
}

fn check_data(
    instruction: CheckInstruction,
    arguments: &VerifyArgsView<'_>,
    place: SnapshotPlace,
    chain_len: usize,
    indexed: &IndexedInstructionsWriter,
    labels: Option<&PlannedLabels>,
) -> Result<Vec<u8>, String> {
    Ok([
        &instruction_discriminator(instruction.name())[..],
        &vec_bytes(arguments.intent)?,
        &vec_bytes(arguments.outputs)?,
        &vec_bytes(arguments.bumps)?,
        &vec_bytes(arguments.builder_bumps)?,
        &arguments.layout.with_snapshot_place(place),
        &[u8::try_from(chain_len).map_err(text)?],
        &vec_bytes(&indexed.bytes)?,
        &vec_bytes(arguments.nested)?,
        &option_bytes(labels.map(|labels| PlannedLabels::check_argument(Some(labels))))?,
    ]
    .concat())
}

/// Where the check puts the guards: in its return data while they fit with what the check returns
/// itself, and in the fee payer's snapshot account otherwise, which costs two more accounts.
/// `verified` is the place that `verify_intent` states.
fn snapshot_place(verified: Option<SnapshotPlace>, guards_len: usize, payload_len: usize) -> SnapshotPlace {
    let returned = 2usize.saturating_add(guards_len).saturating_add(payload_len);

    match verified {
        Some(SnapshotPlace::Account) if returned <= MAX_RETURN_DATA => SnapshotPlace::Returned,
        Some(SnapshotPlace::Account) => SnapshotPlace::Account,
        Some(place @ (SnapshotPlace::Off | SnapshotPlace::Returned)) => place,
        None => SnapshotPlace::Off,
    }
}

/// The bytes that `instruction` returns besides the guards.
fn payload_len(instruction: CheckInstruction, intent: &sdp_intents_planner::PlannedIntent) -> usize {
    match instruction {
        CheckInstruction::CheckIntent => 0,
        CheckInstruction::CheckIntentMessage => intent.text.len(),
        CheckInstruction::CheckIntentDigest => 32,
    }
}

/// The signer inputs other than `pda`. A key that the caller generated for this request names a new
/// account, so an input whose account existed is refused: it could be an account that the caller
/// controls some other way, or the fee payer.
fn new_signers(inputs: &[SignerInput], pda: &Address, fee_payer: &Address) -> Result<Vec<NewSigner>, String> {
    inputs
        .iter()
        .filter(|input| input.address != *pda)
        .map(|input| match input.existed || input.address == *fee_payer {
            true => Err(format!(
                "the signer input `{}` names an account that exists, so no new key signs for it",
                input.name
            )),
            false => Ok(NewSigner { address: input.address, input: input.name.clone() }),
        })
        .collect()
}

fn role(writable: bool, signer: bool) -> AccountRole {
    match (writable, signer) {
        (true, true) => AccountRole::WritableSigner,
        (false, true) => AccountRole::ReadonlySigner,
        (true, false) => AccountRole::Writable,
        (false, false) => AccountRole::Readonly,
    }
}

/// A borsh `Option<Vec<u8>>`: `0`, or `1` and the vector.
fn option_bytes(bytes: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    match bytes {
        None => Ok(vec![0]),
        Some(bytes) => Ok([vec![1], vec_bytes(&bytes)?].concat()),
    }
}

/// The built instructions, which follow `verify_intent` at `position`. The calling program runs
/// them and then calls `assert_intent` itself.
fn built_span(arguments: &VerifyArgsView<'_>, position: usize) -> Result<core::ops::Range<usize>, String> {
    let built = usize::from(arguments.layout.built());
    let first = position.checked_add(1).ok_or("overflow")?;

    Ok(first..first.checked_add(built).ok_or("overflow")?)
}

/// The union of the roles that the instructions of the segment give `address`.
fn role_in(segment: &[Instruction], address: &Address) -> AccountRole {
    let named = segment.iter().flat_map(|instruction| &instruction.accounts).filter(|meta| meta.address == *address);

    named.map(|meta| meta.role).fold(AccountRole::Readonly, AccountRole::union)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VAULT: Address = Address([1; 32]);
    const FEE_PAYER: Address = Address([2; 32]);
    const MINT: Address = Address([3; 32]);

    fn input(name: &str, address: Address, existed: bool) -> SignerInput {
        SignerInput { name: name.to_owned(), address, existed }
    }

    /// Guards that fit the return data with the check's own data go there, and larger ones go to
    /// the snapshot account. An intent without guards keeps none.
    #[test]
    fn the_guards_go_to_the_return_data_while_they_fit() {
        let account = Some(SnapshotPlace::Account);

        assert_eq!(snapshot_place(account, 300, 32), SnapshotPlace::Returned);
        assert_eq!(snapshot_place(account, 990, 32), SnapshotPlace::Returned);
        assert_eq!(snapshot_place(account, 991, 32), SnapshotPlace::Account);
        assert_eq!(snapshot_place(Some(SnapshotPlace::Off), 0, 32), SnapshotPlace::Off);
    }

    /// The vault signs by seeds, so only the mint signs the outer transaction.
    #[test]
    fn every_signer_input_but_the_pda_is_a_new_signer() {
        let inputs = [input("creator", VAULT, true), input("mint", MINT, false)];

        let signers = new_signers(&inputs, &VAULT, &FEE_PAYER).unwrap();

        assert_eq!(signers, [NewSigner { address: MINT, input: "mint".to_owned() }]);
    }

    /// An existing account, or the fee payer, may have another key holder than the caller.
    #[test]
    fn refuses_a_new_signer_whose_account_existed_or_that_pays() {
        let existing = [input("creator", VAULT, true), input("mint", MINT, true)];
        let paying = [input("creator", VAULT, true), input("mint", FEE_PAYER, false)];

        assert!(new_signers(&existing, &VAULT, &FEE_PAYER).unwrap_err().contains("`mint`"));
        assert!(new_signers(&paying, &VAULT, &FEE_PAYER).is_err());
    }
}
