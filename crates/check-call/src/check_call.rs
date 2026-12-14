//! A plan's one intent as the registry's `begin_inner_intent` call, for a program that runs the
//! intent's instructions by CPI (`DESIGN.md`, 4.7). The plan's `begin_intent` already holds every
//! argument, so the call is that instruction's data and accounts, with the segment's instructions
//! passed as data (`sdp_intents_spec::builder::IndexedInstructions`). `sdp_intents_spec::verify_args`
//! reads the arguments.
//!
//! `begin_inner_intent` takes no flow context, so a step of a flow has no call. [`CheckablePlan`]
//! refuses one before any text reaches a signer, because the registry would refuse the call after.

use sdp_intents_guards::{guarded_addresses, Meta};
use sdp_intents_planner::{
    AccountMeta, IndexedInstructionsWriter, Instruction, Plan, PlannedLabels, SignerInput, SignerRole,
};
use sdp_intents_registry_client::{borsh_bytes, instruction_discriminator};
use sdp_intents_spec::verify_args::VerifyArgsView;
use sdp_intents_spec::{AccountRole, Address, END_INTENT, REGISTRY_PROGRAM};

use crate::text;

/// `begin_intent`'s instructions sysvar, then the fee payer, the rent payer, the two indexes, the
/// two versions, the scratch account and the System program, which `begin_inner_intent` takes too.
const BEGIN_FIXED_ACCOUNTS: usize = 9;
const BEGIN_SCRATCH: usize = 7;

/// A plan of one intent that is not a step of a flow, with its `begin_intent` and arguments.
pub struct CheckablePlan<'p> {
    plan: &'p Plan,
    intent: &'p sdp_intents_planner::PlannedIntent,
    position: usize,
    arguments: VerifyArgsView<'p>,
}

impl<'p> CheckablePlan<'p> {
    pub fn new(plan: &'p Plan) -> Result<Self, String> {
        let [intent] = plan.intents.as_slice() else { return Err("the plan holds one intent".to_owned()) };
        let position = intent.verify.ok_or("the intent keeps no begin_intent")?;
        let begin = plan.transaction.instructions.get(position).ok_or("no begin_intent")?;
        let arguments = VerifyArgsView::parse(&begin.data).map_err(text)?;

        if arguments.is_flow_step() {
            return Err(
                "a step of a flow has no check call, because begin_inner_intent takes no flow context".to_owned()
            );
        }

        Ok(Self { plan, intent, position, arguments })
    }
}

/// Whether the registry may match a witness to an intent output that nothing checks when it runs.
/// The calling program picks it from its own state, and adds it after [`CheckCall::data`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UncheckedOutputs {
    Allowed,
    Refused,
}

impl UncheckedOutputs {
    /// The borsh byte of the registry's `UncheckedOutputs`.
    pub fn byte(self) -> u8 {
        match self {
            Self::Allowed => 0,
            Self::Refused => 1,
        }
    }
}

/// The call's data and accounts. The fee payer and the new signers sign it, and `extra` ends the
/// accounts, such as the mints and the organization that the registry renders into the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckCall {
    /// The data of `begin_inner_intent` without the output policy, which the calling program adds.
    pub data: Vec<u8>,
    pub accounts: Vec<AccountMeta>,
    pub expires_at: u64,
    pub rent_cap_lamports: u64,
    pub new_signers: Vec<NewSigner>,
}

/// A signer input other than the PDA. Its key signs the outer transaction, so the account it names
/// must be new: the caller generated the key for this request alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSigner {
    pub address: Address,
    /// The interface input that names it.
    pub input: String,
}

pub struct PdaSpan {
    pub check: CheckCall,
    pub end: Instruction,
}

impl CheckCall {
    /// Compacts the arguments of a span whose instructions the verifier reads from the transaction.
    pub fn compact_passed_span(&self) -> Result<Vec<u8>, String> {
        let accounts = self.accounts.iter().map(|meta| meta.address).collect::<Vec<_>>();

        sdp_intents_bunker_wire::compact_passed_span(&self.data, &accounts).map_err(text)
    }

    /// `pda` is the signer input that the calling program signs for by seeds. Every other signer
    /// input comes from the intent's interface, never from the built instructions' signer flags, and
    /// must name an account that held no lamports and no data when the plan simulated.
    pub fn from_plan(plan: &Plan, extra: &[Address], pda: &Address) -> Result<Self, String> {
        Self::for_pda_span(plan, extra, core::slice::from_ref(pda), &[]).map(|span| span.check)
    }

    /// Builds the check and end call for a span with the outer transaction's writable accounts.
    pub fn for_pda_span(
        plan: &Plan,
        extra: &[Address],
        pdas: &[Address],
        raised_writes: &[Address],
    ) -> Result<PdaSpan, String> {
        let CheckablePlan { plan, intent, position, arguments } = CheckablePlan::new(plan)?;
        let fee_payer = plan.transaction.fee_payer;
        let new_signers = new_signers(&intent.signer_inputs, pdas, &fee_payer)?;

        if plan.signatures.iter().any(|signature| matches!(signature.role, SignerRole::Builder | SignerRole::Provider))
        {
            return Err(
                "a builder's or a provider's signer has no key here: a new account that signs is a signer input"
                    .to_owned(),
            );
        }

        let instructions = &plan.transaction.instructions;
        let begin = instructions.get(position).ok_or("no begin_intent")?;

        let too_few = "begin_intent has too few accounts";
        let fixed = begin.accounts.get(1..BEGIN_FIXED_ACCOUNTS).ok_or(too_few)?;
        let scratch = begin.accounts.get(BEGIN_SCRATCH).ok_or(too_few)?.address;
        let tail = begin.accounts.get(BEGIN_FIXED_ACCOUNTS..).ok_or(too_few)?;
        let witnesses = arguments.witness_accounts().map_err(text)?;
        let witness_start = tail.len().checked_sub(witnesses).ok_or("the witnesses are wrong")?;
        let (tail, witness_accounts) = tail.split_at(witness_start);
        let chain_len =
            tail.len().checked_sub(usize::from(arguments.layout.guarded())).ok_or("the guarded count is wrong")?;
        let built = built_span(&arguments, position)?;
        let segment = instructions.get(built).ok_or("the segment is past the transaction")?;

        let guarded = if raised_writes.is_empty() {
            tail.iter().skip(chain_len).map(|meta| meta.address).collect()
        } else {
            guard_raised_writes(segment, &arguments, &fee_payer, raised_writes)?
        };
        let addresses = tail.iter().take(chain_len).map(|meta| meta.address).chain(guarded.iter().copied()).collect();
        let indexed = IndexedInstructionsWriter::new(addresses, segment.iter()).map_err(text)?;

        let data = check_data(&arguments, chain_len, guarded.len(), &indexed, intent.labels.as_ref())?;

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
                let writable = role_in(segment, &address).writable()
                    || raised_writes.contains(&address)
                    || address == fee_payer
                    || address == scratch;

                meta(address, role(writable, signs(&address)))
            })
            .chain(extra.into_iter().map(|address| meta(address, role(false, signs(&address)))))
            .chain(witness_accounts.iter().map(|witness| meta(witness.address, AccountRole::Readonly)))
            .collect::<Vec<_>>();

        if accounts.first().map(|meta| meta.address) != Some(fee_payer) {
            return Err("the plan's fee payer is not the check's".to_owned());
        }

        let check = Self {
            data,
            accounts,
            expires_at: arguments.layout.expires_at(),
            rent_cap_lamports: arguments.layout.rent_cap_lamports(),
            new_signers,
        };
        let end = end_call(fee_payer, scratch, guarded);

        Ok(PdaSpan { check, end })
    }

    /// The call as a top-level instruction of the registry, with `policy` after the data.
    pub fn instruction(&self, policy: UncheckedOutputs) -> Instruction {
        let data = [&self.data[..], &[policy.byte()]].concat();

        Instruction { program: REGISTRY_PROGRAM, accounts: self.accounts.clone(), data }
    }
}

fn check_data(
    arguments: &VerifyArgsView<'_>,
    chain_len: usize,
    guarded: usize,
    indexed: &IndexedInstructionsWriter,
    labels: Option<&PlannedLabels>,
) -> Result<Vec<u8>, String> {
    Ok([
        &instruction_discriminator("begin_inner_intent")[..],
        &vec_bytes(arguments.intent)?,
        &vec_bytes(arguments.outputs)?,
        &vec_bytes(arguments.bumps)?,
        &vec_bytes(arguments.builder_bumps)?,
        &arguments.layout.with_guarded(u8::try_from(guarded).map_err(text)?),
        &[u8::try_from(chain_len).map_err(text)?],
        &vec_bytes(&indexed.bytes)?,
        &vec_bytes(arguments.nested)?,
        &option_bytes(labels.map(|labels| PlannedLabels::check_argument(Some(labels))))?,
    ]
    .concat())
}

/// The signer inputs other than `pda`. A key that the caller generated for this request names a new
/// account, so an input whose account existed is refused: it could be an account that the caller
/// controls some other way, or the fee payer.
fn new_signers(inputs: &[SignerInput], pdas: &[Address], fee_payer: &Address) -> Result<Vec<NewSigner>, String> {
    inputs
        .iter()
        .filter(|input| !pdas.contains(&input.address))
        .map(|input| match input.existed || input.address == *fee_payer {
            true => Err(format!(
                "the signer input `{}` names an account that exists, so no new key signs for it",
                input.name
            )),
            false => Ok(NewSigner { address: input.address, input: input.name.clone() }),
        })
        .collect()
}

fn guard_raised_writes(
    segment: &[Instruction],
    arguments: &VerifyArgsView<'_>,
    fee_payer: &Address,
    raised_writes: &[Address],
) -> Result<Vec<Address>, String> {
    if !arguments.layout.asserted().ok_or("the assertion flag is invalid")? {
        return Ok(Vec::new());
    }

    Ok(guarded_by_span(segment, raised_writes, fee_payer))
}

/// The accounts that `span` can change, with each account of `raised_writes` taken as writable. The
/// fee payer is always one of them.
pub(crate) fn guarded_by_span(span: &[Instruction], raised_writes: &[Address], fee_payer: &Address) -> Vec<Address> {
    let named = span.iter().flat_map(|ix| &ix.accounts).map(|meta| Meta {
        address: meta.address,
        role: if raised_writes.contains(&meta.address) { meta.role.union(AccountRole::Writable) } else { meta.role },
    });

    guarded_addresses(named, fee_payer)
}

fn end_call(fee_payer: Address, scratch: Address, guarded: Vec<Address>) -> Instruction {
    let accounts = [fee_payer, scratch]
        .into_iter()
        .chain(guarded.into_iter().filter(|address| *address != fee_payer))
        .map(|address| meta(address, AccountRole::Writable))
        .collect();

    Instruction { program: REGISTRY_PROGRAM, accounts, data: END_INTENT.to_vec() }
}

fn meta(address: Address, role: AccountRole) -> AccountMeta {
    AccountMeta { address, role }
}

fn vec_bytes(bytes: &[u8]) -> Result<Vec<u8>, String> {
    borsh_bytes(bytes).ok_or_else(|| "a vector is longer than a borsh length holds".to_owned())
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

/// The built instructions, which follow `begin_intent` at `position`. The calling program runs
/// them and then calls `end_intent` itself.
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

    #[test]
    fn the_policy_byte_is_the_registrys() {
        assert_eq!([UncheckedOutputs::Allowed.byte(), UncheckedOutputs::Refused.byte()], [0, 1]);
    }

    /// The vault signs by seeds, so only the mint signs the outer transaction.
    #[test]
    fn every_signer_input_but_the_pda_is_a_new_signer() {
        let inputs = [input("creator", VAULT, true), input("mint", MINT, false)];

        let signers = new_signers(&inputs, &[VAULT], &FEE_PAYER).unwrap();

        assert_eq!(signers, [NewSigner { address: MINT, input: "mint".to_owned() }]);
    }

    /// An existing account, or the fee payer, may have another key holder than the caller.
    #[test]
    fn refuses_a_new_signer_whose_account_existed_or_that_pays() {
        let existing = [input("creator", VAULT, true), input("mint", MINT, true)];
        let paying = [input("creator", VAULT, true), input("mint", FEE_PAYER, false)];

        assert!(new_signers(&existing, &[VAULT], &FEE_PAYER).unwrap_err().contains("`mint`"));
        assert!(new_signers(&paying, &[VAULT], &FEE_PAYER).is_err());
    }
}
