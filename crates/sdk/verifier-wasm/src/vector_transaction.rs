//! Reads the unsigned Vector transaction that the service prepares with a text. The layout is the one
//! that `intents_check_call::vector::VectorCall` builds. The span rebuild follows `vector-text`'s
//! `span::build`, so the check that the review renders is the check that the verifier program renders.

use std::num::NonZeroU64;

use intents_check_call::vector::{pause_address, signature_buffer, GuardAccounts, VectorWallet};
use intents_compact_invocation::Invocation;
use intents_planner::{json::from_base58, AccountMeta, Instruction, Transaction};
use intents_spec::registry::vector_flow::{BEGIN_FLOW_STEP, FLOW_INVOCATION};
use intents_spec::{AccountRole, Address, END_INTENT, REGISTRY_PROGRAM};

use crate::request_documents::error;

const INSTRUCTIONS_SYSVAR: &str = "Sysvar1nstructions1111111111111111111111111";
const INNER_FIXED_ACCOUNTS: usize = 8;
const SYSTEM_TRANSFER: [u8; 4] = [2, 0, 0, 0];

/// What the review knows before it reads the transaction: the wallet from the chain, and its scope's guard.
pub(crate) struct VectorLayout<'a> {
    pub(crate) core: Address,
    pub(crate) wallet: &'a VectorWallet<'a>,
    pub(crate) scope: Address,
    pub(crate) guard: Option<GuardAccounts>,
    /// The only key whose signature buffer an ML-DSA-44 `Verify` may name.
    pub(crate) signature_writer: Option<Address>,
}

/// What the transaction does: the steps of a flow in order, or the one step of a single intent.
pub(crate) struct VectorOperation {
    pub(crate) issued_at: u64,
    pub(crate) steps: Vec<VectorStep>,
    /// The address that signs the calls: the Vector account or its system wallet.
    pub(crate) authority: Address,
    pub(crate) relay_lamports: Option<NonZeroU64>,
}

pub(crate) struct VectorStep {
    pub(crate) check_accounts: Vec<Address>,
    pub(crate) invocation: Invocation,
    /// The span as `begin_inner_intent` takes it, indexed into the check accounts after the fixed ones.
    pub(crate) span: Vec<u8>,
    /// The calls of the span and its `end_intent`, which any call after them follows.
    pub(crate) calls: usize,
    /// The hash that a `BeginFlowStep` holds of the step's text. The first step has none.
    pub(crate) text_hash: Option<[u8; 32]>,
}

impl VectorLayout<'_> {
    pub(crate) fn read(&self, transaction: &Transaction) -> Result<VectorOperation, String> {
        let calls: Vec<&Instruction> = transaction.instructions.iter().filter(|ix| !ix.is_budget()).collect();
        let [verify, advance, first, staged @ ..] = calls.as_slice() else {
            return Err("the transaction is not one Vector Verify, Advance and Passthrough".to_owned());
        };

        self.check_advance(advance)?;
        let verified = self.verify_call(verify)?;
        let inner = self.passthrough_calls(first)?;
        let authority = self.authority(&inner)?;
        let first_step =
            ReadStep::new(self.step(&verified.first, &inner, authority, None)?, &inner, self, transaction)?;
        let later = staged.chunks(2).map(|pair| match pair {
            [begin, passthrough] => self.staged_step(begin, passthrough, authority, &verified, transaction),
            _ => Err("a flow step is not a BeginFlowStep and a Passthrough".to_owned()),
        });
        let read = std::iter::once(Ok(first_step)).chain(later).collect::<Result<Vec<_>, String>>()?;
        let (last, earlier) = read.split_last().ok_or("the transaction has no step")?;
        if earlier.iter().any(|step| step.relay.is_some()) {
            return Err("only the last step of a flow can pay a relay fee".to_owned());
        }

        let relay_lamports = last.relay;
        let steps: Vec<VectorStep> = read.into_iter().map(|read| read.step).collect();

        if usize::from(verified.steps) != steps.len() {
            return Err("the Verify counts another number of flow steps than the transaction holds".to_owned());
        }

        Ok(VectorOperation { issued_at: verified.issued_at, steps, authority, relay_lamports })
    }

    /// The step that `inner` holds: its span and its end, with the relay payment left in `inner`.
    fn step(
        &self,
        check: &StepCheck<'_>,
        inner: &InnerCalls,
        authority: Address,
        text_hash: Option<[u8; 32]>,
    ) -> Result<VectorStep, String> {
        let invocation = Invocation::decode(check.invocation, &check.accounts).map_err(error)?;
        let passed = invocation.passed_span().map_err(error)?;
        let indexed = check.accounts.get(INNER_FIXED_ACCOUNTS..).ok_or("the check has too few accounts")?;
        let vector_mode = authority == self.wallet.addresses.vector;
        let mut span = SpanWriter::new(indexed, authority, passed.writes(), passed.call_count());
        let mut calls = inner.calls.iter();
        for call in calls.by_ref().take(usize::from(passed.call_count())) {
            if (call.program == self.core) != vector_mode {
                return Err("a span mixes Vector and other calls".to_owned());
            }

            span.write(call)?;
        }

        let span = span.finish()?;
        let end = calls.next().ok_or("the Passthrough has no end_intent")?;
        if end.program != REGISTRY_PROGRAM || end.data != END_INTENT {
            return Err("the span is not followed by end_intent".to_owned());
        }

        let calls = usize::from(passed.call_count()).saturating_add(1);

        Ok(VectorStep { check_accounts: check.accounts.clone(), invocation, span, calls, text_hash })
    }

    /// A later step of a flow: a `BeginFlowStep` that holds its check and the hash of its text, and the
    /// `Passthrough` that runs it. The step signs as the first step does.
    fn staged_step(
        &self,
        begin: &Instruction,
        passthrough: &Instruction,
        authority: Address,
        verified: &VerifyCall<'_>,
        transaction: &Transaction,
    ) -> Result<ReadStep, String> {
        let wallet = self.wallet;
        let vector = wallet.addresses.vector;
        let guard = self
            .guard
            .into_iter()
            .flat_map(|guard| [guard.program, guard.config, guard.counter, wallet.addresses.system]);
        let fixed: Vec<Address> =
            [vector, sysvar()?, REGISTRY_PROGRAM, vector, self.scope].into_iter().chain(guard).collect();
        let addresses: Vec<Address> = begin.accounts.iter().map(|meta| meta.address).collect();
        let accounts =
            addresses.strip_prefix(fixed.as_slice()).ok_or("a BeginFlowStep names another wallet or scope")?;
        let [tag, data @ ..] = begin.data.as_slice() else { return Err("a BeginFlowStep has no data".to_owned()) };
        let (issued_at, data) = data.split_first_chunk::<8>().ok_or("a BeginFlowStep has no issue time")?;
        let (text_hash, invocation) = data.split_first_chunk::<32>().ok_or("a BeginFlowStep has no text hash")?;
        if begin.program != wallet.verifier
            || *tag != BEGIN_FLOW_STEP
            || u64::from_le_bytes(*issued_at) != verified.issued_at
        {
            return Err("a flow step is not a BeginFlowStep of the wallet's verifier at the signed time".to_owned());
        }

        let check = StepCheck { accounts: accounts.to_vec(), invocation };
        let inner = self.passthrough_calls(passthrough)?;
        if self.authority(&inner)? != authority {
            return Err("the steps of a flow sign as different addresses".to_owned());
        }

        let step = self.step(&check, &inner, authority, Some(*text_hash))?;

        ReadStep::new(step, &inner, self, transaction)
    }

    fn check_advance(&self, advance: &Instruction) -> Result<(), String> {
        let accounts: Vec<Address> = advance.accounts.iter().map(|meta| meta.address).collect();
        let data = [&[0][..], &u64::MAX.to_le_bytes()].concat();
        if advance.program != self.core
            || accounts != [self.wallet.addresses.vector, sysvar()?]
            || advance.data != data
            || !advance.accounts.first().is_some_and(|meta| meta.role.writable())
        {
            return Err("the Advance is not the wallet's main nonce advance".to_owned());
        }

        Ok(())
    }

    fn verify_call<'t>(&self, verify: &'t Instruction) -> Result<VerifyCall<'t>, String> {
        let wallet = self.wallet;
        let vector = wallet.addresses.vector;
        let addresses: Vec<Address> = verify.accounts.iter().map(|meta| meta.address).collect();
        let [account, _message, instructions, pause, registry, nonce, rest @ ..] = addresses.as_slice() else {
            return Err("the Verify has too few accounts".to_owned());
        };

        if verify.program != wallet.verifier
            || *account != vector
            || *instructions != sysvar()?
            || *pause != pause_address(&wallet.verifier)?
            || *registry != REGISTRY_PROGRAM
            || *nonce != vector
        {
            return Err("the Verify names another wallet, verifier, registry or nonce".to_owned());
        }

        let guard = self
            .guard
            .into_iter()
            .flat_map(|guard| [guard.program, guard.config, guard.counter, wallet.addresses.system]);
        let after_signature: Vec<Address> = [self.scope].into_iter().chain(guard).collect();
        let check_accounts = signature_location(wallet, self.signature_writer.as_ref(), rest, &after_signature)?;

        let (&[tag], data) = verify.data.split_first_chunk::<1>().ok_or("the Verify has no data")?;
        let (issued_at, data) = data.split_first_chunk::<8>().ok_or("the Verify has no issue time")?;
        let (envelope, invocation) = data.split_first_chunk::<2>().ok_or("the Verify has no envelope length")?;
        if tag != 0 || *envelope != [0, 0] {
            return Err("the Verify is not an unsigned text verification".to_owned());
        }

        let (steps, first_count, invocation) = match invocation {
            [FLOW_INVOCATION, count, first_count, rest @ ..] if *count >= 2 => {
                (*count, usize::from(*first_count), rest)
            }
            single => (1, check_accounts.len(), single),
        };
        let first_accounts =
            check_accounts.get(..first_count).ok_or("the Verify counts too many accounts for its first step")?;

        Ok(VerifyCall {
            issued_at: u64::from_le_bytes(*issued_at),
            first: StepCheck { accounts: first_accounts.to_vec(), invocation },
            steps,
        })
    }

    fn passthrough_calls(&self, passthrough: &Instruction) -> Result<InnerCalls, String> {
        let malformed = || "the Passthrough is malformed".to_owned();
        let mut metas = passthrough.accounts.iter();
        let fixed: Vec<Address> = metas.by_ref().take(2).map(|meta| meta.address).collect();
        if passthrough.program != self.core || fixed != [sysvar()?, self.wallet.addresses.vector] {
            return Err("the Passthrough names another program or wallet".to_owned());
        }

        let (&[one, signers, system_mode, count], mut data) =
            passthrough.data.split_first_chunk::<4>().ok_or_else(malformed)?;
        if one != 1 || signers != 1 || system_mode > 1 {
            return Err(malformed());
        }

        let mut calls = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let (&[accounts, low, high], rest) = data.split_first_chunk::<3>().ok_or_else(malformed)?;
            let (call_data, rest) =
                rest.split_at_checked(usize::from(u16::from_le_bytes([low, high]))).ok_or_else(malformed)?;
            data = rest;
            let program = metas.next().ok_or_else(malformed)?.address;
            let accounts: Vec<AccountMeta> = metas.by_ref().take(usize::from(accounts)).copied().collect();
            calls.push(InnerCall { program, accounts, data: call_data.to_vec() });
        }

        if !data.is_empty() || metas.next().is_some() {
            return Err(malformed());
        }

        Ok(InnerCalls { system_mode: system_mode == 1, calls })
    }

    fn authority(&self, inner: &InnerCalls) -> Result<Address, String> {
        let vector_mode = inner.calls.first().is_some_and(|call| call.program == self.core);
        match (vector_mode, inner.system_mode) {
            (true, false) => Ok(self.wallet.addresses.vector),
            (false, true) => Ok(self.wallet.addresses.system),
            (true, true) | (false, false) => Err("the Passthrough signing mode does not match its calls".to_owned()),
        }
    }
}

/// A step and the relay payment that follows its `end_intent`.
struct ReadStep {
    step: VectorStep,
    relay: Option<NonZeroU64>,
}

impl ReadStep {
    fn new(
        step: VectorStep,
        inner: &InnerCalls,
        layout: &VectorLayout<'_>,
        transaction: &Transaction,
    ) -> Result<Self, String> {
        let tail = inner.calls.get(step.calls..).ok_or("the Passthrough has no end_intent")?;
        let relay = relay_payment(tail, layout.authority(inner)?, layout.wallet.addresses.system, transaction)?;

        Ok(Self { step, relay })
    }
}

/// The System transfer that pays a relay after `end_intent`, from the system wallet to the fee payer.
fn relay_payment(
    rest: &[InnerCall],
    authority: Address,
    system: Address,
    transaction: &Transaction,
) -> Result<Option<NonZeroU64>, String> {
    let payment = match rest {
        [] => return Ok(None),
        [payment] if authority == system => payment,
        _ => return Err("the Passthrough has calls after end_intent other than one relay payment".to_owned()),
    };
    let accounts: Vec<Address> = payment.accounts.iter().map(|meta| meta.address).collect();
    let amount = payment.data.strip_prefix(&SYSTEM_TRANSFER).and_then(|amount| <[u8; 8]>::try_from(amount).ok());
    let amount = amount.map(u64::from_le_bytes).and_then(NonZeroU64::new);
    match amount {
        Some(amount) if payment.program == Address::default() && accounts == [system, transaction.fee_payer] => {
            Ok(Some(amount))
        }
        _ => Err("the relay payment is not one System transfer from the wallet to the fee payer".to_owned()),
    }
}

/// The check accounts after the fixed ones. An ML-DSA-44 `Verify` holds its signature inline, or names
/// the signature buffer of `writer` before the scope. A buffer of another writer is refused.
fn signature_location<'a>(
    wallet: &VectorWallet<'_>,
    writer: Option<&Address>,
    rest: &'a [Address],
    after_signature: &[Address],
) -> Result<&'a [Address], String> {
    let buffered = match (wallet.key.len(), writer) {
        (32, _) | (_, None) => None,
        (_, Some(writer)) => Some(signature_buffer(&wallet.verifier, writer)?),
    };
    let with_buffer = buffered.and_then(|buffer| rest.strip_prefix(&[buffer][..]));

    with_buffer
        .or(Some(rest))
        .and_then(|accounts| accounts.strip_prefix(after_signature))
        .ok_or_else(|| "the Verify names another signature buffer, scope or guard".to_owned())
}

fn sysvar() -> Result<Address, String> {
    from_base58(INSTRUCTIONS_SYSVAR).ok_or_else(|| "the instructions sysvar address is invalid".to_owned())
}

struct VerifyCall<'t> {
    issued_at: u64,
    first: StepCheck<'t>,
    /// The number of steps of the flow, or one.
    steps: u8,
}

/// The check accounts of a step and its compact invocation.
struct StepCheck<'t> {
    accounts: Vec<Address>,
    invocation: &'t [u8],
}

struct InnerCalls {
    system_mode: bool,
    calls: Vec<InnerCall>,
}

struct InnerCall {
    program: Address,
    accounts: Vec<AccountMeta>,
    data: Vec<u8>,
}

/// Writes each span call as `begin_inner_intent` indexes it. The authority signs by seeds, so it is a
/// signer in the span although the transaction does not mark it.
struct SpanWriter<'a> {
    indexed: &'a [Address],
    authority: Address,
    writes: WritableBits<'a>,
    bytes: Vec<u8>,
    authority_named: bool,
}

impl<'a> SpanWriter<'a> {
    fn new(indexed: &'a [Address], authority: Address, writes: &'a [u8], count: u8) -> Self {
        let writes = WritableBits { remaining: writes, byte: 0, left: 0 };

        Self { indexed, authority, writes, bytes: vec![count], authority_named: false }
    }

    fn write(&mut self, call: &InnerCall) -> Result<(), String> {
        let count = u8::try_from(call.accounts.len()).map_err(error)?;
        let len = u16::try_from(call.data.len()).map_err(error)?;
        let program = self.index(&call.program)?;
        self.bytes.extend_from_slice(&[program, count]);
        self.bytes.extend_from_slice(&len.to_le_bytes());
        for meta in &call.accounts {
            let signs = meta.address == self.authority;
            self.authority_named |= signs;
            let writable = self.writes.read()?;
            if writable && !meta.role.writable() {
                return Err("the span declares a write that the transaction does not allow".to_owned());
            }

            let index = self.index(&meta.address)?;
            self.bytes.extend_from_slice(&[index, u8::from(AccountRole::new(writable, signs || meta.role.signer()))]);
        }

        self.bytes.extend_from_slice(&call.data);

        Ok(())
    }

    fn index(&self, address: &Address) -> Result<u8, String> {
        let position = self
            .indexed
            .iter()
            .position(|named| named == address)
            .ok_or("the span names an account outside the check")?;

        u8::try_from(position).map_err(error)
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        if !self.authority_named || !self.writes.remaining.is_empty() || self.writes.byte != 0 {
            return Err("the span does not name its signer, or its writable bits do not match".to_owned());
        }

        Ok(self.bytes)
    }
}

struct WritableBits<'a> {
    remaining: &'a [u8],
    byte: u8,
    left: u8,
}

impl WritableBits<'_> {
    fn read(&mut self) -> Result<bool, String> {
        if self.left == 0 {
            let (&byte, rest) = self.remaining.split_first().ok_or("the span has too few writable bits")?;
            self.remaining = rest;
            self.byte = byte;
            self.left = 8;
        }

        let writable = self.byte & 1 != 0;
        self.byte >>= 1;
        self.left = self.left.saturating_sub(1);

        Ok(writable)
    }
}
