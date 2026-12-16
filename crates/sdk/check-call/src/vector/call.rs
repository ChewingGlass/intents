use std::num::NonZeroU64;

use sha2::{Digest, Sha256};

use solana_address::Address as SolanaAddress;

use intents_planner::{AccountMeta, Budget, Instruction, Plan, PlannedIntent, Transaction};
use intents_registry_client::find_program_address;
use intents_render::AtomicFlowText;
use intents_spec::chain::cluster::Cluster;
use intents_spec::registry::scope::{GuardTarget, GUARD_COUNTER_SEED};
use intents_spec::registry::vector_flow::{BEGIN_FLOW_STEP, FLOW_INVOCATION};
use intents_spec::{AccountRole, Address, END_INTENT, REGISTRY_PROGRAM};
use intents_vector_text::{
    vector_cancel_message, vector_message_suffix, vector_relay_message, vector_rent_block, MessageAge, MessageWindow,
    RelayFee,
};

use crate::check_call::{guarded_by_span, CheckCall, NewSigner, PdaSpan};

use super::{pause_address, VectorAddresses, VectorLane, VectorWallet, MESSAGE_PLACEHOLDER};

pub(crate) const SYSVAR: Address =
    Address(SolanaAddress::from_str_const("Sysvar1nstructions1111111111111111111111111").to_bytes());
pub(crate) const TRANSFER: [u8; 4] = [2, 0, 0, 0];

#[derive(Clone, Copy, Debug)]
pub struct GuardAccounts {
    pub program: Address,
    pub config: Address,
    pub counter: Address,
}

impl GuardAccounts {
    pub fn derive(target: GuardTarget, scope: &Address, wallet: &Address) -> Result<Self, String> {
        let counter =
            find_program_address(&[GUARD_COUNTER_SEED, &scope.0, &wallet.0], &target.program).map_err(crate::text)?;

        Ok(Self { program: target.program, config: target.config, counter })
    }

    fn metas(self, system: Address) -> [AccountMeta; 4] {
        [read(self.program), read(self.config), writable(self.counter), read(system)]
    }
}

/// Where `Verify` holds the owner's signature. A signature buffer holds an ML-DSA-44 signature only
/// when the transaction cannot hold its 2,420 bytes. An Ed25519 signature is always inline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureSlot {
    Inline,
    /// The buffer of `writer`, the only key that can write or close it. It is the fee payer of a
    /// direct send, and the payer of the page for a relay.
    Buffer {
        writer: Address,
    },
}

pub struct VectorTerms<'a> {
    pub core: Address,
    pub wallet: VectorWallet<'a>,
    pub signature: SignatureSlot,
    pub cluster: Cluster,
    pub issued_at: u64,
    pub now: u64,
    pub maximum_age: MessageAge,
    pub relay: Option<NonZeroU64>,
    pub guard: Option<GuardAccounts>,
}

/// A cancel moves the main nonce, which stops every unsent text, or one lane's nonce. A relayed
/// cancel pays `relay` from the system wallet to the fee payer.
pub struct VectorCancel<'a> {
    pub core: Address,
    pub wallet: VectorWallet<'a>,
    pub signature: SignatureSlot,
    pub cluster: Cluster,
    pub lane: Option<VectorLane>,
    pub fee_payer: Address,
    pub relay: Option<NonZeroU64>,
}

#[derive(Clone, Debug)]
pub struct VectorCall {
    pub transaction: Transaction,
    pub text: String,
    /// The owner's public key in the encoding of its verifier.
    pub key: Vec<u8>,
    /// The effective nonce: the main nonce, or the hash of the lane's nonce and the main nonce.
    pub nonce: [u8; 32],
    pub lane: Option<Address>,
    /// The accounts that the intent creates with keys that the caller generated. Each key signs the
    /// transaction beside the fee payer.
    pub new_signers: Vec<Address>,
    pub signature: SignatureSlot,
}

/// Why a plan has no Vector call. The variants other than `Invalid` name what the call cannot place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VectorCallError {
    /// A planned instruction that is not the intent's check, its span or its `end_intent`.
    Unplaced {
        position: usize,
    },
    NewSignerIsWallet {
        address: Address,
    },
    NewSignerUnsigned {
        address: Address,
    },
    /// A signer that is neither the fee payer nor a new signer.
    OtherSigner {
        address: Address,
    },
    Invalid(String),
}

impl core::fmt::Display for VectorCallError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let address = |address: &Address| SolanaAddress::from(address.0);
        match self {
            Self::Unplaced { position } => {
                write!(formatter, "the Vector call cannot place planned instruction {position}")
            }
            Self::NewSignerIsWallet { address: new } => {
                write!(formatter, "the new signer {} is the wallet", address(new))
            }
            Self::NewSignerUnsigned { address: new } => {
                write!(formatter, "the new signer {} does not sign the passthrough", address(new))
            }
            Self::OtherSigner { address: other } => {
                write!(formatter, "{} signs, but it is neither the fee payer nor a new signer", address(other))
            }
            Self::Invalid(reason) => formatter.write_str(reason),
        }
    }
}

impl From<String> for VectorCallError {
    fn from(reason: String) -> Self {
        Self::Invalid(reason)
    }
}

impl From<&str> for VectorCallError {
    fn from(reason: &str) -> Self {
        Self::Invalid(reason.to_owned())
    }
}

impl From<VectorCallError> for String {
    fn from(error: VectorCallError) -> Self {
        error.to_string()
    }
}

/// The text of an atomic flow, before the wallet's suffix. Each part is the text of one step, with its
/// rent block and validity window.
pub fn flow_text(signer: &Address, parts: &[&str]) -> Result<String, String> {
    let mut flow = AtomicFlowText::new(signer);
    parts.iter().try_for_each(|part| flow.push(part)).map_err(crate::text)?;

    Ok(flow.finish())
}

/// The hash that a `BeginFlowStep` holds of its step's text.
pub fn step_text_hash(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

/// One checked plan of a Vector call: its calls inside `Passthrough`, its check, and its text.
struct Step {
    calls: Vec<Instruction>,
    check_accounts: Vec<AccountMeta>,
    invocation: Vec<u8>,
    text: String,
    outer: Address,
    new_signers: Vec<NewSigner>,
}

impl Step {
    fn new(plan: &Plan, terms: &VectorTerms<'_>, relay: Option<NonZeroU64>) -> Result<Self, VectorCallError> {
        let [intent] = plan.intents.as_slice() else { return Err("a Vector step needs one checked plan".into()) };
        refuse_unplaced(plan, intent)?;
        let span = plan.transaction.instructions.get(intent.span.clone()).ok_or("missing checked span")?;
        let wallet = terms.wallet.addresses;
        let outer = if span.iter().all(|instruction| instruction.program == terms.core) {
            wallet.vector
        } else {
            wallet.system
        };
        if span.is_empty()
            || (outer == wallet.system && span.iter().any(|instruction| instruction.program == terms.core))
        {
            return Err("a Vector span must use one signing address".into());
        }

        if relay.is_some() && outer != wallet.system {
            return Err("a Vector administration span cannot pay a relay fee".into());
        }

        let raised = [wallet.vector, wallet.system];
        let raised = if relay.is_some() { &raised[..] } else { &raised[..1] };
        let PdaSpan { check, mut end } = CheckCall::for_pda_span(plan, &intent.message_accounts, &[outer], raised)?;
        let invocation = check.compact_passed_span()?;
        let window =
            MessageWindow::new(terms.issued_at, check.expires_at, terms.now, terms.maximum_age).map_err(crate::text)?;
        let rent_payer = check.accounts.get(1).map(|meta| meta.address);
        let rent = match rent_payer == Some(wallet.system) {
            true => {
                let label = intent.labels.as_ref().and_then(|labels| labels.owner_label.as_deref());

                vector_rent_block(check.rent_cap_lamports, &wallet.system, label)
            }
            false => String::new(),
        };

        if let Some(guard) = terms.guard {
            let scope = terms.wallet.scope_address()?;
            let payer = plan.transaction.fee_payer;
            GuardEnd { payer, system: wallet.system, scope, guard }.append(&mut end, span, raised);
        }

        let payment = relay.map(|amount| payment(wallet.system, plan.transaction.fee_payer, amount));

        Ok(Self {
            calls: span.iter().cloned().chain([end]).chain(payment).collect(),
            check_accounts: check.accounts,
            invocation,
            text: format!("{}\n\n{rent}{}", intent.text, window.text()),
            outer,
            new_signers: check.new_signers,
        })
    }

    /// The instruction that starts this step of a flow, and the `Passthrough` that runs it.
    fn staged(&self, terms: &VectorTerms<'_>) -> Result<[Instruction; 2], String> {
        let vector = terms.wallet.addresses.vector;
        let guard = terms.guard.into_iter().flat_map(|guard| guard.metas(terms.wallet.addresses.system));
        let accounts = [vector, SYSVAR, REGISTRY_PROGRAM, vector, terms.wallet.scope_address()?]
            .into_iter()
            .map(read)
            .chain(guard)
            .chain(self.check_accounts.iter().copied())
            .collect();
        let data =
            [&[BEGIN_FLOW_STEP][..], &terms.issued_at.to_le_bytes(), &step_text_hash(&self.text), &self.invocation]
                .concat();
        let begin = Instruction { program: terms.wallet.verifier, accounts, data };

        Ok([begin, passthrough(terms.core, vector, self.outer, &self.calls)?])
    }
}

/// The first step's check, with the flow's step count in front, and every step's accounts once.
fn flow_verify(terms: &VectorTerms<'_>, steps: &[Step]) -> Result<Instruction, VectorCallError> {
    let [first, ..] = steps else { return Err("a flow needs steps".into()) };
    let count = u8::try_from(steps.len()).map_err(crate::text)?;
    let first_count = u8::try_from(first.check_accounts.len()).map_err(crate::text)?;
    let accounts = steps.iter().skip(1).flat_map(|step| &step.check_accounts).fold(
        first.check_accounts.clone(),
        |mut all, meta| {
            if all.iter().all(|known| known.address != meta.address) {
                all.push(*meta);
            }

            all
        },
    );
    let invocation = [&[FLOW_INVOCATION, count, first_count][..], &first.invocation].concat();

    Ok(verify(terms, accounts, &invocation)?)
}

impl VectorCall {
    pub fn from_plan(plan: &Plan, terms: &VectorTerms<'_>) -> Result<Self, VectorCallError> {
        Self::from_plans(core::slice::from_ref(plan), terms)
    }

    /// One call for the checked plans, in order. Several plans make an atomic flow: one text, one
    /// signature and one transaction, in which each plan after the first has a `BeginFlowStep`.
    pub fn from_plans(plans: &[Plan], terms: &VectorTerms<'_>) -> Result<Self, VectorCallError> {
        let [first_plan, ..] = plans else { return Err("a Vector call needs a checked plan".into()) };
        let last = plans.len().saturating_sub(1);
        let steps = plans
            .iter()
            .enumerate()
            .map(|(index, plan)| Step::new(plan, terms, terms.relay.filter(|_| index == last)))
            .collect::<Result<Vec<_>, _>>()?;
        let [first, later @ ..] = steps.as_slice() else { return Err("a Vector call needs a checked plan".into()) };
        let wallet = terms.wallet.addresses;
        let payer = first_plan.transaction.fee_payer;
        if later.iter().any(|step| step.outer != first.outer) {
            return Err("the steps of a Vector flow must use one signing address".into());
        }

        let parts: Vec<&str> = steps.iter().map(|step| step.text.as_str()).collect();
        let unpaid_text = match later.is_empty() {
            true => first.text.clone(),
            false => flow_text(&first.outer, &parts)?,
        };
        let text = match terms.relay {
            Some(relay) => vector_relay_message(&unpaid_text, terms.cluster, &terms.wallet.nonce, relay, payer)
                .ok_or("missing validity window")?,
            None => format!("{unpaid_text}{}", vector_message_suffix(terms.cluster, &terms.wallet.nonce)),
        };

        let verify = match later.is_empty() {
            true => verify(terms, first.check_accounts.clone(), &first.invocation)?,
            false => flow_verify(terms, &steps)?,
        };
        let staged = later.iter().map(|step| step.staged(terms)).collect::<Result<Vec<_>, _>>()?;
        let instructions: Vec<Instruction> = [
            verify,
            advance(terms.core, wallet.vector, None),
            passthrough(terms.core, wallet.vector, first.outer, &first.calls)?,
        ]
        .into_iter()
        .chain(staged.into_iter().flatten())
        .collect();
        let transaction = Transaction { instructions, ..first_plan.transaction.clone() };
        let new_signers: Vec<NewSigner> = steps.into_iter().flat_map(|step| step.new_signers).collect();
        let new_signers = signing_new_accounts(&transaction, terms.core, &new_signers, wallet)?;

        Ok(Self {
            transaction,
            text,
            key: terms.wallet.key.to_vec(),
            nonce: terms.wallet.nonce,
            lane: None,
            new_signers,
            signature: terms.signature,
        })
    }

    /// A `Verify` of the cancel text and an `Advance`. A relayed cancel adds a `Passthrough` that only
    /// pays the relay fee. The verifier refuses anything else that runs as the wallet, so the signed
    /// text can only move this nonce and pay that fee.
    pub fn cancel(cancel: &VectorCancel<'_>) -> Result<Self, String> {
        let wallet = cancel.wallet.addresses;
        let lane = cancel.lane.map(|lane| lane.address);
        let nonce = cancel.wallet.effective_nonce(cancel.lane.as_ref());
        let buffer = buffer_account(&cancel.wallet, cancel.signature)?;
        let relayed = match cancel.relay {
            Some(_) => vec![pause_address(&cancel.wallet.verifier)?, cancel.wallet.scope_address()?],
            None => Vec::new(),
        };
        let accounts = [wallet.vector, MESSAGE_PLACEHOLDER, SYSVAR, lane.unwrap_or(wallet.vector)]
            .into_iter()
            .chain(buffer)
            .chain(relayed);
        let verify = Instruction {
            program: cancel.wallet.verifier,
            accounts: accounts.map(read).collect(),
            data: [&[0][..], &0u64.to_le_bytes(), &[0, 0]].concat(),
        };
        let payment = cancel
            .relay
            .map(|amount| {
                passthrough(
                    cancel.core,
                    wallet.vector,
                    wallet.system,
                    &[payment(wallet.system, cancel.fee_payer, amount)],
                )
            })
            .transpose()?;
        let instructions = [verify, advance(cancel.core, wallet.vector, lane)].into_iter().chain(payment).collect();
        let transaction = Transaction {
            fee_payer: cancel.fee_payer,
            instructions,
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        };
        let fee = cancel.relay.map(|amount| RelayFee { mint: Address::default(), amount, recipient: cancel.fee_payer });

        Ok(Self {
            transaction,
            text: vector_cancel_message(cancel.cluster, lane.as_ref(), &nonce, fee.as_ref()),
            key: cancel.wallet.key.to_vec(),
            nonce,
            lane,
            new_signers: Vec::new(),
            signature: cancel.signature,
        })
    }

    /// The transaction of an owner who signed the raw text.
    pub fn signed_transaction(&self, signature: &[u8]) -> Result<Transaction, String> {
        self.signed_text(Vec::new())?.transaction(signature)
    }
}

/// The call carries the intent's check as `Verify`, its span inside `Passthrough`, and its own
/// `end_intent` in place of the plan's.
fn refuse_unplaced(plan: &Plan, intent: &PlannedIntent) -> Result<(), VectorCallError> {
    let end = |instruction: &Instruction| instruction.program == REGISTRY_PROGRAM && instruction.data == END_INTENT;

    plan.transaction.instructions.iter().enumerate().try_for_each(|(position, instruction)| {
        let placed = intent.verify == Some(position)
            || intent.span.contains(&position)
            || (position == intent.span.end && end(instruction));

        placed.then_some(()).ok_or(VectorCallError::Unplaced { position })
    })
}

/// The addresses of `new_signers`. Each one signs the passthrough, and only they and the fee payer
/// sign the transaction. The wallet signs by seeds inside Vector, so it is never a new signer.
fn signing_new_accounts(
    transaction: &Transaction,
    core: Address,
    new_signers: &[NewSigner],
    wallet: VectorAddresses,
) -> Result<Vec<Address>, VectorCallError> {
    let addresses: Vec<Address> = new_signers.iter().map(|new| new.address).collect();
    let passthroughs = || transaction.instructions.iter().filter(|ix| ix.program == core).flat_map(|ix| &ix.accounts);
    let signs_passthrough =
        |address: &Address| passthroughs().any(|meta| meta.address == *address && meta.role.signer());

    if let Some(address) = addresses.iter().find(|address| [wallet.vector, wallet.system].contains(address)) {
        return Err(VectorCallError::NewSignerIsWallet { address: *address });
    }

    if let Some(address) = addresses.iter().find(|address| !signs_passthrough(address)) {
        return Err(VectorCallError::NewSignerUnsigned { address: *address });
    }

    match transaction
        .signers()
        .into_iter()
        .find(|signer| *signer != transaction.fee_payer && !addresses.contains(signer))
    {
        Some(address) => Err(VectorCallError::OtherSigner { address }),
        None => Ok(addresses),
    }
}

/// The signature buffer that `Verify` names after its nonce slot, if `slot` is one.
fn buffer_account(wallet: &VectorWallet<'_>, slot: SignatureSlot) -> Result<Option<Address>, String> {
    match (slot, wallet.key.len()) {
        (SignatureSlot::Inline, _) => Ok(None),
        (SignatureSlot::Buffer { .. }, 32) => Err("an Ed25519 signature is always inline".to_owned()),
        (SignatureSlot::Buffer { writer }, _) => signature_buffer(&wallet.verifier, &writer).map(Some),
    }
}

/// The signature buffer of a verifier that reads its signature from an account. Only `writer` writes it.
pub fn signature_buffer(verifier: &Address, writer: &Address) -> Result<Address, String> {
    find_program_address(&[b"signature", &writer.0], verifier).map_err(crate::text)
}

fn verify(terms: &VectorTerms<'_>, check: Vec<AccountMeta>, invocation: &[u8]) -> Result<Instruction, String> {
    let wallet = terms.wallet.addresses;
    let fixed = [
        wallet.vector,
        MESSAGE_PLACEHOLDER,
        SYSVAR,
        pause_address(&terms.wallet.verifier)?,
        REGISTRY_PROGRAM,
        wallet.vector,
    ];
    let guard = terms.guard.into_iter().flat_map(|guard| guard.metas(wallet.system));
    let buffer = buffer_account(&terms.wallet, terms.signature)?;
    let fixed = fixed.into_iter().chain(buffer);
    let accounts = fixed.chain([terms.wallet.scope_address()?]).map(read).chain(guard).chain(check).collect();
    let data = [&[0][..], &terms.issued_at.to_le_bytes(), &[0, 0], invocation].concat();

    Ok(Instruction { program: terms.wallet.verifier, accounts, data })
}

fn advance(core: Address, vector: Address, lane: Option<Address>) -> Instruction {
    Instruction {
        program: core,
        accounts: [writable(vector)].into_iter().chain(lane.map(writable)).chain([read(SYSVAR)]).collect(),
        data: [&[0][..], &u64::MAX.to_le_bytes()].concat(),
    }
}

fn payment(wallet: Address, payer: Address, amount: NonZeroU64) -> Instruction {
    Instruction {
        program: Address::default(),
        accounts: vec![AccountMeta { address: wallet, role: AccountRole::WritableSigner }, writable(payer)],
        data: [&TRANSFER[..], &amount.get().to_le_bytes()].concat(),
    }
}

fn passthrough(core: Address, vector: Address, signer: Address, calls: &[Instruction]) -> Result<Instruction, String> {
    let mut accounts = vec![read(SYSVAR), read(vector)];
    let count = u8::try_from(calls.len()).map_err(crate::text)?;
    let mut data = vec![1, 1, u8::from(vector != signer), count];
    for ix in calls {
        let accounts_count = u8::try_from(ix.accounts.len()).map_err(crate::text)?;
        if accounts_count > 64 {
            return Err("a Vector inner call can take up to 64 accounts".into());
        }

        let length = u16::try_from(ix.data.len()).map_err(crate::text)?;
        data.push(accounts_count);
        data.extend_from_slice(&length.to_le_bytes());
        data.extend_from_slice(&ix.data);
        accounts.push(read(ix.program));
        accounts.extend(ix.accounts.iter().map(|meta| {
            let role = AccountRole::new(meta.role.writable(), meta.role.signer() && meta.address != signer);
            AccountMeta { address: meta.address, role }
        }));
    }

    Ok(Instruction { program: core, accounts, data })
}

struct GuardEnd {
    payer: Address,
    system: Address,
    scope: Address,
    guard: GuardAccounts,
}

impl GuardEnd {
    fn append(self, end: &mut Instruction, span: &[Instruction], raised: &[Address]) {
        let tracked = guarded_by_span(span, raised, &self.payer)
            .into_iter()
            .filter(|address| *address != self.payer && *address != self.system);
        end.accounts
            .extend(self.guard.metas(self.system).into_iter().chain([read(self.scope)]).chain(tracked.map(read)));
    }
}

fn read(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Readonly }
}

fn writable(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Writable }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEE_PAYER: Address = Address([1; 32]);
    const MINT: Address = Address([2; 32]);
    const CORE: Address = Address([8; 32]);
    const WALLET: VectorAddresses = VectorAddresses { vector: Address([3; 32]), system: Address([4; 32]) };

    fn signer(address: Address) -> AccountMeta {
        AccountMeta { address, role: AccountRole::WritableSigner }
    }

    fn new_signer(address: Address) -> NewSigner {
        NewSigner { address, input: "mint".to_owned() }
    }

    /// A Verify that the fee payer signs, then a passthrough whose accounts are `passed`.
    fn built(passed: Vec<AccountMeta>) -> Transaction {
        let verify = Instruction { program: Address([9; 32]), accounts: vec![signer(FEE_PAYER)], data: vec![] };
        let passthrough = Instruction { program: CORE, accounts: passed, data: vec![] };

        Transaction {
            fee_payer: FEE_PAYER,
            instructions: vec![verify, passthrough],
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        }
    }

    #[test]
    fn a_new_signer_signs_the_passthrough_beside_the_fee_payer() {
        let transaction = built(vec![read(WALLET.system), signer(MINT)]);

        assert_eq!(signing_new_accounts(&transaction, CORE, &[new_signer(MINT)], WALLET), Ok(vec![MINT]));
    }

    /// A new signer that does not sign, a new signer that is the wallet, and a signer that is no new
    /// signer are refused.
    #[test]
    fn every_other_signer_shape_is_refused() {
        let unsigned = built(vec![writable(MINT)]);
        assert_eq!(
            signing_new_accounts(&unsigned, CORE, &[new_signer(MINT)], WALLET),
            Err(VectorCallError::NewSignerUnsigned { address: MINT })
        );

        let wallet = built(vec![signer(WALLET.system)]);
        assert_eq!(
            signing_new_accounts(&wallet, CORE, &[new_signer(WALLET.system)], WALLET),
            Err(VectorCallError::NewSignerIsWallet { address: WALLET.system })
        );

        let other = built(vec![signer(MINT)]);
        assert_eq!(
            signing_new_accounts(&other, CORE, &[], WALLET),
            Err(VectorCallError::OtherSigner { address: MINT })
        );
    }
}
