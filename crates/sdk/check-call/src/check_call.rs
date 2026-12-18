//! A plan's one intent as the registry's `begin_inner_intent` call, for a program that runs the
//! intent's instructions by CPI (`DESIGN.md`, 4.7). The plan's step of `execute` already holds every
//! argument, so the call is that step's data and accounts, with the built instructions passed as
//! data (`intents_spec::builder::IndexedInstructions`). `intents_spec::invocation::verify_args`
//! reads the arguments.

use intents_guards::{guarded_addresses, Meta};
use intents_planner::{
    AccountMeta, IndexedInstructionsWriter, Instruction, Plan, PlannedIntent, PlannedLabels, SignerInput, SignerRole,
};
use intents_registry_client::{borsh_bytes, instruction_discriminator, scratch_address};
use intents_spec::invocation::execute_args::{ExecuteArgsView, StepView};
use intents_spec::{AccountRole, Address, END_INTENT, EXECUTE, REGISTRY_PROGRAM};

use crate::text;

/// The two indexes and the two versions start a step's accounts.
const BEGIN_DOCUMENTS: usize = 4;
const SYSTEM_PROGRAM: Address = Address([0; 32]);

/// The one step of a plan's `execute`, with its accounts looked up by position. A direct intent
/// keeps its step outside the transaction.
struct PlannedStep<'p> {
    args: StepView<'p>,
    expires_at: u64,
    fee_payer: Address,
    rent_payer: Address,
    /// The two indexes, the two versions, the recipe's accounts, then the nested intents' accounts.
    accounts: Vec<AccountMeta>,
}

impl<'p> PlannedStep<'p> {
    fn of(plan: &'p Plan, intent: &'p PlannedIntent) -> Result<Self, String> {
        let at_verify = intent.verify.and_then(|position| plan.transaction.instructions.get(position));
        let execute = at_verify.or(intent.direct.as_ref()).ok_or("the intent keeps no step of execute")?;
        let data = execute.data.strip_prefix(&EXECUTE[..]).ok_or("the step is not in execute")?;
        let args = ExecuteArgsView::parse(data).map_err(text)?;
        let mut steps = args.steps();
        let (Some(step), None) = (steps.next(), steps.next()) else { return Err("execute holds one step".to_owned()) };
        let step = step.map_err(text)?;
        let [fee_payer, rent_payer, _, remaining @ ..] = execute.accounts.as_slice() else {
            return Err("execute has too few accounts".to_owned());
        };
        let account =
            |position: &u8| remaining.get(usize::from(*position)).copied().ok_or("a position is past the accounts");
        let accounts = step.accounts.iter().map(account).collect::<Result<_, _>>()?;

        Ok(Self {
            args: step,
            expires_at: args.expires_at,
            fee_payer: fee_payer.address,
            rent_payer: rent_payer.address,
            accounts,
        })
    }
}

/// Whether the registry may match an output intent to an intent output that nothing checks when it runs.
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

        intents_spec::invocation::compact_passed_span(&self.data, &accounts).map_err(text)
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
        let [intent] = plan.intents.as_slice() else { return Err("the plan holds one intent".to_owned()) };
        let step = PlannedStep::of(plan, intent)?;
        let fee_payer = plan.transaction.fee_payer;
        let new_signers = new_signers(&intent.signer_inputs, pdas, &fee_payer)?;

        if plan.signatures.iter().any(|signature| matches!(signature.role, SignerRole::Builder | SignerRole::Provider))
        {
            return Err(
                "a builder's or a provider's signer has no key here: a new account that signs is a signer input"
                    .to_owned(),
            );
        }

        if step.fee_payer != fee_payer {
            return Err("the plan's fee payer is not the check's".to_owned());
        }

        let too_few = "the step has too few accounts";
        let scratch = scratch_address(&fee_payer).map_err(text)?;
        let meta = |address: Address| AccountMeta { address, role: AccountRole::Readonly };
        let documents = step.accounts.get(..BEGIN_DOCUMENTS).ok_or(too_few)?;
        let fixed = [meta(step.fee_payer), meta(step.rent_payer)]
            .into_iter()
            .chain(documents.iter().copied())
            .chain([meta(scratch), meta(SYSTEM_PROGRAM)]);
        let fixed: Vec<AccountMeta> = fixed.collect();
        let nested = step.args.nested().map_err(text)?;
        let output_intent_start = step.accounts.len().checked_sub(nested.accounts().map_err(text)?).ok_or(too_few)?;
        let output_intent_accounts = step.accounts.get(output_intent_start..).ok_or(too_few)?;
        let chain_end = BEGIN_DOCUMENTS.checked_add(step.args.chain_len.count()).ok_or(too_few)?;
        let chain = step.accounts.get(BEGIN_DOCUMENTS..chain_end).ok_or(too_few)?;
        let segment = intent.built.as_slice();

        let guarded = guarded_by_span(segment, raised_writes, &fee_payer);
        let addresses = chain.iter().map(|meta| meta.address).chain(guarded.iter().copied()).collect();
        let indexed = IndexedInstructionsWriter::new(addresses, segment.iter()).map_err(text)?;

        let data = check_data(&step, guarded.len(), &indexed, intent)?;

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

                meta_with(address, role(writable, signs(&address)))
            })
            .chain(extra.into_iter().map(|address| meta_with(address, role(false, signs(&address)))))
            .chain(output_intent_accounts.iter().map(|output_intent| meta(output_intent.address)))
            .collect::<Vec<_>>();

        let check =
            Self { data, accounts, expires_at: step.expires_at, rent_cap_lamports: step.args.rent_cap, new_signers };
        let end = end_call(fee_payer, scratch, guarded);

        Ok(PdaSpan { check, end })
    }

    /// The call as a top-level instruction of the registry, with `policy` after the data.
    pub fn instruction(&self, policy: UncheckedOutputs) -> Instruction {
        let data = [&self.data[..], &[policy.byte()]].concat();

        Instruction { program: REGISTRY_PROGRAM, accounts: self.accounts.clone(), data }
    }
}

/// `begin_inner_intent`'s data: the step's arguments with the segment layout, the chain, the
/// built instructions over the chain and the guarded accounts, the nested intents and the labels.
fn check_data(
    step: &PlannedStep<'_>,
    guarded: usize,
    indexed: &IndexedInstructionsWriter,
    intent: &PlannedIntent,
) -> Result<Vec<u8>, String> {
    let args = &step.args;
    let guarded = u8::try_from(guarded).map_err(|_| "too many guarded accounts")?;
    let built = u8::try_from(intent.built.len()).map_err(text)?;

    Ok([
        &instruction_discriminator("begin_inner_intent")[..],
        &vec_bytes(args.intent)?,
        &vec_bytes(args.outputs)?,
        &vec_bytes(args.bumps)?,
        &vec_bytes(args.builder_bumps)?,
        &args.rent_cap.to_le_bytes(),
        &[guarded, built],
        &step.expires_at.to_le_bytes(),
        &[args.chain_len.get()],
        &vec_bytes(&indexed.bytes)?,
        args.nested,
        &PlannedLabels::check_argument(intent.labels.as_ref()).map_err(text)?,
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
        .map(|address| meta_with(address, AccountRole::Writable))
        .collect();

    Instruction { program: REGISTRY_PROGRAM, accounts, data: END_INTENT.to_vec() }
}

fn meta_with(address: Address, role: AccountRole) -> AccountMeta {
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
