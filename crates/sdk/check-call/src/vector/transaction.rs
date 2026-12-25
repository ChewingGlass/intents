//! A plan as one Vector transaction: `[Verify] [Advance] [Passthrough]`. The `Passthrough` runs the
//! plan's `execute`, or the built instructions of a `runs: direct` intent, as the wallet. `Verify`
//! holds the registry part of the text, and the verifier passes it to the registry's
//! `check_render_v1` or `check_direct_v1` with the tail of its accounts (`DESIGN.md`, 8.3).
//!
//! The tail holds every account that the calls name and that the registry's text reads, each
//! once, and starts with the registry program. A direct op's tail continues with the remaining
//! accounts of its one-step `execute`, and its step names each account by its place in the tail.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use solana_address::Address as SolanaAddress;

use intents_owner_schemes::SignatureLocation;
use intents_planner::{
    AccountMeta, Instruction, Plan, PlannedIntent, PlannedLabels, SignerInput, SignerKind, Transaction,
};
use intents_render::{base58, bundle_text, printed_text, relay_line, RelayLine, RentLine, StepText};
use intents_spec::chain::cluster::Cluster;
use intents_spec::invocation::direct_args::{DirectArgsView, DirectStepView};
use intents_spec::invocation::execute_args::ExecuteArgsView;
use intents_spec::registry::checks::MAX_CHECKED_TEXT_LEN;
use intents_spec::wire::PodU16;
use intents_spec::{AccountRole, Address, Now, StatedTimes, UnixSeconds, EXECUTE, REGISTRY_PROGRAM};
use intents_vector_text::{vector_cancel_message, vector_message_suffix, MessageAge, MessageWindow};

use super::instructions::{advance, passthrough, read, transfer, VerifyRequest, SYSVAR};
use super::MESSAGE_PLACEHOLDER;
use super::{pause_address, signature_buffer, VectorAddresses, VectorLane, VectorPrograms, VectorWallet};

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

/// What a text states beyond its plan. The window must fit the scope's `maximum_age` at `now`.
#[derive(Clone, Copy, Debug)]
pub struct VectorTerms {
    pub cluster: Cluster,
    pub signature: SignatureSlot,
    pub issued_at: u64,
    pub now: u64,
    pub maximum_age: MessageAge,
    /// Lamports from the system wallet to the fee payer.
    pub relay_fee: Option<NonZeroU64>,
    /// The nonce account whose nonce the text names, or the main nonce.
    pub lane: Option<VectorLane>,
}

/// Who pays a cancel.
#[derive(Clone, Copy, Debug)]
pub enum CancelPayment<'a> {
    /// The fee payer pays the network fee, and the wallet pays nothing.
    FeePayer(Address),
    /// `execute` with no step (`intents_planner::fee_only_execute`), which pays the relay fee.
    Relayed(&'a Instruction),
}

/// The registry part of the text, which the registry check returns to the verifier, and the whole
/// text that the owner signs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedTextParts {
    pub registry: String,
    pub signed: String,
}

impl SignedTextParts {
    /// Refuses a registry text that does not fit the registry check's return data. The rest of the
    /// signed text then fits a Ledger (`vector-text`'s `text.rs`).
    fn new(registry: String, signed: String) -> Result<Self, CallError> {
        match registry.len() {
            used if used > MAX_CHECKED_TEXT_LEN => Err(CallError::TextTooLong { used }),
            _ => Ok(Self { registry, signed }),
        }
    }
}

#[derive(Clone, Debug)]
pub struct VectorTransaction {
    /// The transaction with an empty envelope and no owner signature.
    pub transaction: Transaction,
    pub text: SignedTextParts,
    /// The owner's public key in the encoding of its verifier.
    pub key: Vec<u8>,
    /// The effective nonce: the main nonce, or the hash of the lane's nonce and the main nonce.
    pub nonce: [u8; 32],
    pub lane: Option<Address>,
    /// The accounts that the intents create with keys that the caller generated. Each key signs the
    /// transaction beside the fee payer.
    pub new_signers: Vec<Address>,
    pub signature: SignatureSlot,
}

/// Why a plan has no Vector transaction. The variants other than `Invalid` name what the transaction
/// cannot hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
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
    /// The registry part of the owner's text is longer than the registry check returns.
    TextTooLong {
        used: usize,
    },
    /// A relay fee leaves the system wallet, which does not sign a Vector administration op.
    AdministrationRelayFee,
    Invalid(String),
}

impl core::fmt::Display for CallError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let address = |address: &Address| SolanaAddress::from(address.0);
        match self {
            Self::NewSignerIsWallet { address: new } => {
                write!(formatter, "the new signer {} is the wallet", address(new))
            }
            Self::NewSignerUnsigned { address: new } => {
                write!(formatter, "the new signer {} does not sign the passthrough", address(new))
            }
            Self::OtherSigner { address: other } => {
                write!(formatter, "{} signs, but it is neither the fee payer nor a new signer", address(other))
            }
            Self::TextTooLong { used } => write!(
                formatter,
                "the text is {used} bytes, and the registry returns at most {MAX_CHECKED_TEXT_LEN}. Plan fewer intents.",
            ),
            Self::AdministrationRelayFee => {
                formatter.write_str("a Vector administration op cannot pay a relay fee; send it without the relay")
            }
            Self::Invalid(reason) => formatter.write_str(reason),
        }
    }
}

impl From<String> for CallError {
    fn from(reason: String) -> Self {
        Self::Invalid(reason)
    }
}

impl From<&str> for CallError {
    fn from(reason: &str) -> Self {
        Self::Invalid(reason.to_owned())
    }
}

impl From<CallError> for String {
    fn from(error: CallError) -> Self {
        error.to_string()
    }
}

/// An `execute` with its arguments and its fixed accounts.
struct ExecuteCall<'i> {
    args: ExecuteArgsView<'i>,
    fee_payer: Address,
    rent_payer: Address,
    remaining: &'i [AccountMeta],
}

impl<'i> ExecuteCall<'i> {
    fn read(instruction: &'i Instruction) -> Result<Self, CallError> {
        let data = instruction.data.strip_prefix(&EXECUTE[..]).filter(|_| instruction.program == REGISTRY_PROGRAM);
        let args =
            ExecuteArgsView::parse(data.ok_or("the call is not the registry's execute")?).map_err(crate::text)?;
        let [fee_payer, rent_payer, _, remaining @ ..] = instruction.accounts.as_slice() else {
            return Err("execute has too few accounts".into());
        };

        Ok(Self { args, fee_payer: fee_payer.address, rent_payer: rent_payer.address, remaining })
    }

    /// Refuses an `execute` whose principal is not `system` or whose relay fee is not `relay_fee`.
    fn require_terms(&self, system: Address, relay_fee: Option<NonZeroU64>) -> Result<(), CallError> {
        let principal = self.args.principal.and_then(|slot| self.remaining.get(slot.position()));
        if principal.map(|meta| meta.address) != Some(system) {
            return Err("the plan's execute names another principal than the system wallet".into());
        }

        if self.args.relay_fee != relay_fee.map(NonZeroU64::get) {
            return Err("the plan's execute pays another relay fee than the text".into());
        }

        Ok(())
    }
}

/// What every transaction of one wallet and one set of terms shares.
struct Build<'b> {
    wallet: &'b VectorWallet<'b>,
    terms: &'b VectorTerms,
    core: Address,
}

impl VectorTransaction {
    /// The plan's `execute`, which the `Passthrough` runs as the system wallet.
    pub fn execute(plan: &Plan, wallet: &VectorWallet<'_>, terms: &VectorTerms) -> Result<Self, CallError> {
        let build = Build::new(wallet, terms);
        let system = wallet.addresses.system;
        let [planned] = plan.transaction.instructions.as_slice() else {
            return Err("the plan is not one execute".into());
        };

        let call = ExecuteCall::read(planned)?;
        call.require_terms(system, terms.relay_fee)?;
        if call.args.issued_at != terms.issued_at {
            return Err("the plan's execute starts its window at another time than the text".into());
        }

        require_one_step_per_intent(plan.intents.len(), call.args.steps.len())?;

        let labels = bundle_labels(plan.intents.iter().filter_map(|intent| intent.labels.as_ref()));
        let rent_payer = printed_rent_payer(&call, system, labels.as_ref());
        let steps = plan
            .intents
            .iter()
            .zip(&call.args.steps)
            .map(|(intent, step)| {
                let payer = rent_payer.as_deref().filter(|_| step.rent_cap > 0);

                StepText { part: &intent.part, rent: payer.map(|payer| RentLine { lamports: step.rent_cap, payer }) }
            })
            .collect::<Vec<_>>();
        let registry = build.registry_text(&steps, call.args.expires_at, plan.transaction.fee_payer)?;

        let execute = with_labels(planned, &call, labels.as_ref())?;
        let tail = tail(&execute.accounts, &[], &plan.intents, labels.as_ref());
        let verify = build.verify(&VerifyRequest::Execute, &tail)?;
        let inputs: Vec<&SignerInput> = plan.intents.iter().flat_map(|intent| &intent.signer_inputs).collect();
        let new_signers = new_signers(&inputs, system)?;

        build.finish(
            plan,
            verify,
            passthrough(build.core, wallet.addresses.vector, system, &[execute])?,
            registry,
            new_signers,
        )
    }

    /// The built instructions of a `runs: direct` intent, which the `Passthrough` runs as the
    /// wallet. The Vector account signs a call of the Vector program, and the system wallet any other.
    pub fn direct(plan: &Plan, wallet: &VectorWallet<'_>, terms: &VectorTerms) -> Result<Self, CallError> {
        let build = Build::new(wallet, terms);
        let [intent] = plan.intents.as_slice() else { return Err("a direct op is the only intent of its plan".into()) };
        let call = ExecuteCall::read(intent.direct.as_ref().ok_or("the intent does not run direct")?)?;
        let [step] = call.args.steps[..] else { return Err("a direct op has one step".into()) };
        let built = &plan.transaction.instructions;
        let authority = build.authority(built)?;
        let fee_payer = plan.transaction.fee_payer;
        call.require_terms(wallet.addresses.system, terms.relay_fee)?;

        let fee = terms.relay_fee.map(|fee| {
            let recipient = AccountMeta { address: fee_payer, role: AccountRole::WritableSigner };
            transfer(authority, recipient, fee.get())
        });
        let calls: Vec<Instruction> = built.iter().cloned().chain(fee).collect();

        let labels = bundle_labels(plan.intents.iter().filter_map(|intent| intent.labels.as_ref()));
        let registry =
            build.registry_text(&[StepText { part: &intent.part, rent: None }], call.args.expires_at, fee_payer)?;
        let called = calls
            .iter()
            .flat_map(|call| core::iter::once(call.program).chain(call.accounts.iter().map(|meta| meta.address)));
        let tail = tail(call.remaining, &called.collect::<Vec<_>>(), &plan.intents, labels.as_ref());
        // The tail holds each address once, so a remaining account that is also the registry
        // program has no place of its own: each position is found by address.
        let position = |at: &u8| {
            let address = call.remaining.get(usize::from(*at))?.address;

            tail.iter().position(|named| *named == address).and_then(|found| u8::try_from(found).ok())
        };
        let positions = step.accounts.iter().map(position).collect::<Option<Vec<u8>>>();
        let positions = positions.ok_or("a direct op names too many accounts")?;
        let direct = DirectArgsView {
            step: DirectStepView { accounts: &positions, ..DirectStepView::of(step) },
            expires_at: call.args.expires_at,
            issued_at: call.args.issued_at,
            relay_fee: terms.relay_fee.map(NonZeroU64::get),
            labels: labels.as_ref().map(PlannedLabels::view).or(call.args.labels),
        }
        .bytes()
        .map_err(crate::text)?;
        let verify = build.verify(&VerifyRequest::Direct { direct: &direct }, &tail)?;
        let new_signers = new_signers(&intent.signer_inputs.iter().collect::<Vec<_>>(), authority)?;

        build.finish(
            plan,
            verify,
            passthrough(build.core, wallet.addresses.vector, authority, &calls)?,
            registry,
            new_signers,
        )
    }

    /// A `Verify` of the cancel text and an `Advance`. A relayed cancel adds a `Passthrough` of an
    /// `execute` with no step, whose only effect is the relay fee.
    pub fn cancel(
        wallet: &VectorWallet<'_>,
        terms: &VectorTerms,
        payment: CancelPayment<'_>,
    ) -> Result<Self, CallError> {
        let build = Build::new(wallet, terms);
        let lane = terms.lane.map(|lane| lane.address);
        let nonce = wallet.effective_nonce(terms.lane.as_ref());
        let nonce_or_vector = lane.unwrap_or(wallet.addresses.vector);
        let fixed =
            [wallet.addresses.vector, MESSAGE_PLACEHOLDER, SYSVAR, nonce_or_vector].into_iter().chain(build.buffer()?);
        let fixed: Vec<Address> = fixed.collect();

        let (fee_payer, relayed) = match payment {
            CancelPayment::FeePayer(fee_payer) if terms.relay_fee.is_none() => (fee_payer, None),
            CancelPayment::FeePayer(_) => return Err("a relay fee needs the execute that pays it".into()),
            CancelPayment::Relayed(execute) => {
                let call = ExecuteCall::read(execute)?;
                call.require_terms(wallet.addresses.system, terms.relay_fee)?;
                if !call.args.steps.is_empty() {
                    return Err("a relayed cancel runs no step".into());
                }

                (call.fee_payer, Some(execute))
            }
        };

        let relay = terms.relay_fee.map(|fee| relay_line(fee.get(), &fee_payer));
        let signed = vector_cancel_message(terms.cluster, lane.as_ref(), &nonce, relay.as_deref());
        let registry = relay.unwrap_or_default();
        let (verify, payment) = match relayed {
            None => (build.instruction(&fixed, &VerifyRequest::Cancel)?, None),
            Some(execute) => {
                let relay_accounts = [pause_address(&wallet.verifier)?, REGISTRY_PROGRAM];
                let tail = tail(&execute.accounts, &[], &[], None);
                let accounts: Vec<Address> = fixed.iter().copied().chain(relay_accounts).chain(tail).collect();
                let passthrough = passthrough(
                    build.core,
                    wallet.addresses.vector,
                    wallet.addresses.system,
                    std::slice::from_ref(execute),
                )?;

                (build.instruction(&accounts, &VerifyRequest::RelayedCancel)?, Some(passthrough))
            }
        };

        let instructions =
            [verify, advance(build.core, wallet.addresses.vector, lane)].into_iter().chain(payment).collect();
        let transaction =
            Transaction { fee_payer, instructions, budget: intents_planner::Budget::MAXIMUM, priority_fee_lamports: 0 };

        Ok(Self {
            transaction,
            text: SignedTextParts::new(registry, signed)?,
            key: wallet.key.to_vec(),
            nonce,
            lane,
            new_signers: Vec::new(),
            signature: terms.signature,
        })
    }

    /// The transaction of an owner who signed the raw text.
    pub fn signed_transaction(&self, signature: &[u8]) -> Result<Transaction, String> {
        self.signed_text(Vec::new())?.transaction(signature)
    }
}

impl<'b> Build<'b> {
    fn new(wallet: &'b VectorWallet<'b>, terms: &'b VectorTerms) -> Self {
        Self { wallet, terms, core: VectorPrograms::for_cluster(terms.cluster).core }
    }

    /// The signing address of `calls`: the Vector account for calls of the Vector program, and the
    /// system wallet for any other. A relay fee leaves the system wallet, so only it pays one.
    fn authority(&self, calls: &[Instruction]) -> Result<Address, CallError> {
        let VectorAddresses { vector, system } = self.wallet.addresses;
        let of_vector = calls.iter().filter(|call| call.program == self.core).count();

        match (of_vector, calls.len()) {
            (_, 0) => Err("a direct op has no instruction".into()),
            (0, _) => Ok(system),
            (all, len) if all == len && self.terms.relay_fee.is_none() => Ok(vector),
            (all, len) if all == len => Err(CallError::AdministrationRelayFee),
            _ => Err("a direct op must use one signing address".into()),
        }
    }

    /// The registry part of the text: each step's part and rent line, the relay line and the window.
    fn registry_text(&self, steps: &[StepText<'_>], expires_at: u64, fee_payer: Address) -> Result<String, CallError> {
        let terms = self.terms;
        let window = MessageWindow::new(
            StatedTimes { issued_at: UnixSeconds(terms.issued_at), expires_at: UnixSeconds(expires_at) },
            Now(UnixSeconds(terms.now)),
            terms.maximum_age,
        )
        .map_err(|_| "the validity window is outside the wallet's message lifetime")?;
        let relay = terms.relay_fee.map(|fee| RelayLine { lamports: fee.get(), recipient: &fee_payer });

        bundle_text(steps, relay, &window.text()).map_err(|error| crate::text(error).into())
    }

    /// The signature buffer that `Verify` names after its nonce slot, if the terms use one.
    fn buffer(&self) -> Result<Option<Address>, CallError> {
        match (self.terms.signature, self.wallet.scheme.signature()) {
            (SignatureSlot::Inline, _) => Ok(None),
            (SignatureSlot::Buffer { .. }, SignatureLocation::Inline(_)) => {
                Err("an Ed25519 signature is always inline".into())
            }
            (SignatureSlot::Buffer { writer }, SignatureLocation::InlineOrBuffer(_)) => {
                Ok(Some(signature_buffer(&self.wallet.verifier, &writer)?))
            }
        }
    }

    /// `Verify` of an intent: the wallet, the nonce slot, the buffer, the pause, the registry, then `tail`.
    fn verify(&self, request: &VerifyRequest<'_>, tail: &[Address]) -> Result<Instruction, CallError> {
        let wallet = self.wallet;
        let nonce_or_vector = self.terms.lane.map_or(wallet.addresses.vector, |lane| lane.address);
        let fixed = [wallet.addresses.vector, MESSAGE_PLACEHOLDER, SYSVAR, nonce_or_vector];
        let registry = [pause_address(&wallet.verifier)?, REGISTRY_PROGRAM];
        let accounts: Vec<Address> =
            fixed.into_iter().chain(self.buffer()?).chain(registry).chain(tail.iter().copied()).collect();

        self.instruction(&accounts, request)
    }

    fn instruction(&self, accounts: &[Address], request: &VerifyRequest<'_>) -> Result<Instruction, CallError> {
        Ok(Instruction {
            program: self.wallet.verifier,
            accounts: accounts.iter().copied().map(read).collect(),
            data: request.data()?,
        })
    }

    /// `[Verify] [Advance] [Passthrough]` with the plan's budget, and the signers that it allows.
    fn finish(
        &self,
        plan: &Plan,
        verify: Instruction,
        passthrough: Instruction,
        registry: String,
        new_signers: Vec<Address>,
    ) -> Result<VectorTransaction, CallError> {
        let wallet = self.wallet;
        let lane = self.terms.lane.map(|lane| lane.address);
        let nonce = wallet.effective_nonce(self.terms.lane.as_ref());
        let instructions = vec![verify, advance(self.core, wallet.addresses.vector, lane), passthrough];
        let transaction = Transaction { instructions, ..plan.transaction.clone() };
        let new_signers = signing_new_accounts(&transaction, self.core, &new_signers, wallet.addresses)?;
        let signed = [registry.as_str(), &vector_message_suffix(self.terms.cluster, &nonce)].concat();

        Ok(VectorTransaction {
            transaction,
            text: SignedTextParts::new(registry, signed)?,
            key: wallet.key.to_vec(),
            nonce,
            lane,
            new_signers,
            signature: self.terms.signature,
        })
    }
}

/// The text pairs each intent with the step at the same position, so the counts must match.
fn require_one_step_per_intent(intents: usize, steps: usize) -> Result<(), CallError> {
    if intents != steps {
        return Err("the plan's execute has another number of steps than the plan has intents".into());
    }

    Ok(())
}

/// The payer that a step's `Rent:` line names: the system wallet's label in its own book, or its
/// address. Only a step whose rent the system wallet pays has the line.
fn printed_rent_payer(call: &ExecuteCall<'_>, system: Address, labels: Option<&PlannedLabels>) -> Option<String> {
    let label = labels.and_then(|labels| labels.owner_label.as_deref());

    (call.rent_payer == system).then(|| label.map_or_else(|| base58(&system), printed_text))
}

/// The book and the hints of every intent's text, which the registry renders each step with. Each
/// text hints every entry whose label it holds, so the union renders each text unchanged.
fn bundle_labels<'l>(labels: impl Iterator<Item = &'l PlannedLabels>) -> Option<PlannedLabels> {
    let labeled: Vec<&PlannedLabels> = labels.collect();
    let first = labeled.first()?;
    let hints: BTreeSet<u16> = labeled.iter().flat_map(|labels| &labels.hints).map(|hint| hint.get()).collect();
    let owner_label = labeled.iter().find_map(|labels| labels.owner_label.clone());

    Some(PlannedLabels { book: first.book, hints: hints.into_iter().map(PodU16::new).collect(), owner_label })
}

/// `planned` with the labels that the registry renders its text with. Without them, `planned` keeps
/// the book that its `in label book` limits read.
fn with_labels(
    planned: &Instruction,
    call: &ExecuteCall<'_>,
    labels: Option<&PlannedLabels>,
) -> Result<Instruction, CallError> {
    let args = ExecuteArgsView { labels: labels.map(PlannedLabels::view).or(call.args.labels), ..call.args.clone() };

    Ok(Instruction { data: args.instruction_data().map_err(crate::text)?, ..planned.clone() })
}

/// The registry program, `first` in order, then each address of `called`, of the intents' message
/// accounts and of the book, each once.
fn tail(
    first: &[AccountMeta],
    called: &[Address],
    intents: &[PlannedIntent],
    labels: Option<&PlannedLabels>,
) -> Vec<Address> {
    let message_accounts = intents.iter().flat_map(|intent| intent.message_accounts.iter().copied());
    let named = first.iter().map(|meta| meta.address).chain(called.iter().copied()).chain(message_accounts);

    named.chain(labels.map(|labels| labels.book)).fold(vec![REGISTRY_PROGRAM], |mut unique, address| {
        if !unique.contains(&address) {
            unique.push(address);
        }

        unique
    })
}

/// The declared new accounts, whose keys the caller generated for this request. `authority` is the
/// only other signer input, because the wallet's program signs only for it.
fn new_signers(inputs: &[&SignerInput], authority: Address) -> Result<Vec<Address>, CallError> {
    inputs
        .iter()
        .filter(|input| input.kind == SignerKind::NewAccount || input.address != authority)
        .map(|input| match input.kind {
            SignerKind::NewAccount => Ok(input.address),
            SignerKind::Authority => {
                Err(format!("the signer input `{}` names an authority other than the wallet", input.name).into())
            }
        })
        .collect()
}

/// `new_signers` once each. Each one signs the passthrough, and only they and the fee payer sign
/// the transaction. The wallet signs by seeds inside Vector, so it is never a new signer.
fn signing_new_accounts(
    transaction: &Transaction,
    core: Address,
    new_signers: &[Address],
    wallet: VectorAddresses,
) -> Result<Vec<Address>, CallError> {
    let addresses = new_signers.iter().fold(Vec::new(), |mut unique, address| {
        if !unique.contains(address) {
            unique.push(*address);
        }

        unique
    });
    let passthroughs = || transaction.instructions.iter().filter(|ix| ix.program == core).flat_map(|ix| &ix.accounts);
    let signs_passthrough =
        |address: &Address| passthroughs().any(|meta| meta.address == *address && meta.role.signer());

    if let Some(address) = addresses.iter().find(|address| [wallet.vector, wallet.system].contains(address)) {
        return Err(CallError::NewSignerIsWallet { address: *address });
    }

    if let Some(address) = addresses.iter().find(|address| !signs_passthrough(address)) {
        return Err(CallError::NewSignerUnsigned { address: *address });
    }

    match transaction
        .signers()
        .into_iter()
        .find(|signer| *signer != transaction.fee_payer && !addresses.contains(signer))
    {
        Some(address) => Err(CallError::OtherSigner { address }),
        None => Ok(addresses),
    }
}

#[cfg(test)]
mod tests {
    use intents_planner::Budget;

    use super::super::instructions::writable;
    use super::*;

    const FEE_PAYER: Address = Address([1; 32]);
    const MINT: Address = Address([2; 32]);
    const CORE: Address = Address([8; 32]);
    const WALLET: VectorAddresses = VectorAddresses { vector: Address([3; 32]), system: Address([4; 32]) };

    fn signer(address: Address) -> AccountMeta {
        AccountMeta { address, role: AccountRole::WritableSigner }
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

        assert_eq!(signing_new_accounts(&transaction, CORE, &[MINT], WALLET), Ok(vec![MINT]));
    }

    /// A new signer that does not sign, a new signer that is the wallet, and a signer that is no new
    /// signer are refused.
    #[test]
    fn every_other_signer_shape_is_refused() {
        let unsigned = built(vec![writable(MINT)]);
        assert_eq!(
            signing_new_accounts(&unsigned, CORE, &[MINT], WALLET),
            Err(CallError::NewSignerUnsigned { address: MINT })
        );

        let wallet = built(vec![signer(WALLET.system)]);
        assert_eq!(
            signing_new_accounts(&wallet, CORE, &[WALLET.system], WALLET),
            Err(CallError::NewSignerIsWallet { address: WALLET.system })
        );

        let other = built(vec![signer(MINT)]);
        assert_eq!(signing_new_accounts(&other, CORE, &[], WALLET), Err(CallError::OtherSigner { address: MINT }));
    }

    #[test]
    fn refuses_an_execute_whose_step_count_differs_from_the_intent_count() {
        assert!(require_one_step_per_intent(2, 2).is_ok());
        assert!(require_one_step_per_intent(2, 1).is_err());
        assert!(require_one_step_per_intent(1, 2).is_err());
    }

    fn input(name: &str, address: Address, kind: SignerKind) -> SignerInput {
        SignerInput { name: name.to_owned(), address, kind }
    }

    /// The system wallet signs by seeds, so only the mint signs the outer transaction. An authority
    /// other than the wallet has no signature, whatever its account holds.
    #[test]
    fn only_a_declared_new_account_is_a_new_signer() {
        let wallet = input("creator", WALLET.system, SignerKind::Authority);
        let mint = input("mint", MINT, SignerKind::NewAccount);
        let other = input("mint", MINT, SignerKind::Authority);

        assert_eq!(new_signers(&[&wallet, &mint], WALLET.system), Ok(vec![MINT]));
        assert!(new_signers(&[&wallet, &other], WALLET.system).is_err());
    }

    /// A wallet that holds nothing looks like a new account.
    #[test]
    fn the_wallet_is_never_a_new_signer() {
        let wallet = input("account", WALLET.system, SignerKind::NewAccount);
        let named = new_signers(&[&wallet], WALLET.system).unwrap();
        let transaction = built(vec![signer(WALLET.system)]);

        assert_eq!(
            signing_new_accounts(&transaction, CORE, &named, WALLET),
            Err(CallError::NewSignerIsWallet { address: WALLET.system })
        );
    }

    fn labels(hints: &[u16], owner_label: Option<&str>) -> PlannedLabels {
        PlannedLabels {
            book: Address([5; 32]),
            hints: hints.iter().copied().map(PodU16::new).collect(),
            owner_label: owner_label.map(str::to_owned),
        }
    }

    #[test]
    fn a_bundle_hints_each_entry_that_any_text_hints() {
        let texts = [labels(&[3, 1], None), labels(&[1, 2], Some("vault"))];

        assert_eq!(bundle_labels(texts.iter()), Some(labels(&[1, 2, 3], Some("vault"))));
        assert_eq!(bundle_labels([].iter()), None);
    }

    /// The registry part ends at what the registry check returns. The suffix does not count.
    #[test]
    fn a_registry_text_ends_at_the_return_data_limit() {
        let text = |len: usize| SignedTextParts::new("a".repeat(len), String::new()).map(|text| text.registry.len());

        assert_eq!(text(1_024), Ok(1_024));
        assert_eq!(text(1_025), Err(CallError::TextTooLong { used: 1_025 }));
    }
}
