//! Reads the unsigned Vector transaction that the service prepares with a text. The layout is the one
//! that `sdp_intents_check_call::vector::VectorCall` builds. The span rebuild follows `vector-text`'s
//! `span::build`, so the check that the review renders is the check that the verifier program renders.

use std::num::NonZeroU64;

use sdp_intents_bunker_wire::Invocation;
use sdp_intents_check_call::vector::{pause_address, signature_buffer, GuardAccounts, VectorWallet};
use sdp_intents_planner::{json::from_base58, AccountMeta, Instruction, Transaction};
use sdp_intents_spec::vector_flow::FLOW_INVOCATION;
use sdp_intents_spec::{AccountRole, Address, END_INTENT, REGISTRY_PROGRAM};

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
}

pub(crate) struct VectorOperation {
    pub(crate) issued_at: u64,
    pub(crate) check_accounts: Vec<Address>,
    pub(crate) invocation: Invocation,
    /// The span as `begin_inner_intent` takes it, indexed into the check accounts after the fixed ones.
    pub(crate) span: Vec<u8>,
    /// The address that signs the span's calls: the Vector account or its system wallet.
    pub(crate) authority: Address,
    pub(crate) relay_lamports: Option<NonZeroU64>,
}

impl VectorLayout<'_> {
    pub(crate) fn read(&self, transaction: &Transaction) -> Result<VectorOperation, String> {
        let calls: Vec<&Instruction> = transaction.instructions.iter().filter(|ix| !ix.is_budget()).collect();
        let [verify, advance, passthrough] = calls.as_slice() else {
            return Err("the transaction is not one Vector Verify, Advance and Passthrough".to_owned());
        };

        self.check_advance(advance)?;
        let verified = self.verify_call(verify, &transaction.fee_payer)?;
        let inner = self.passthrough_calls(passthrough)?;
        let invocation = Invocation::decode(verified.invocation, &verified.check_accounts).map_err(error)?;
        let passed = invocation.passed_span().map_err(error)?;
        let indexed = verified.check_accounts.get(INNER_FIXED_ACCOUNTS..).ok_or("the check has too few accounts")?;
        let authority = self.authority(&inner)?;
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

        let relay_lamports = relay_payment(calls.as_slice(), authority, self.wallet.addresses.system, transaction)?;

        Ok(VectorOperation {
            issued_at: verified.issued_at,
            check_accounts: verified.check_accounts,
            invocation,
            span,
            authority,
            relay_lamports,
        })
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

    fn verify_call<'t>(&self, verify: &'t Instruction, fee_payer: &Address) -> Result<VerifyCall<'t>, String> {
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

        let buffer = match wallet.key.len() {
            32 => None,
            _ => Some(signature_buffer(&wallet.verifier, fee_payer)?),
        };
        let guard = self
            .guard
            .into_iter()
            .flat_map(|guard| [guard.program, guard.config, guard.counter, wallet.addresses.system]);
        let fixed: Vec<Address> = buffer.into_iter().chain([self.scope]).chain(guard).collect();
        let check_accounts =
            rest.strip_prefix(fixed.as_slice()).ok_or("the Verify names another signature buffer, scope or guard")?;

        let (&[tag], data) = verify.data.split_first_chunk::<1>().ok_or("the Verify has no data")?;
        let (issued_at, data) = data.split_first_chunk::<8>().ok_or("the Verify has no issue time")?;
        let (envelope, invocation) = data.split_first_chunk::<2>().ok_or("the Verify has no envelope length")?;
        if tag != 0 || *envelope != [0, 0] {
            return Err("the Verify is not an unsigned text verification".to_owned());
        }

        if matches!(invocation, [FLOW_INVOCATION, count, ..] if *count >= 2) {
            return Err("the review takes one step, not a flow".to_owned());
        }

        Ok(VerifyCall {
            issued_at: u64::from_le_bytes(*issued_at),
            check_accounts: check_accounts.to_vec(),
            invocation,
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

fn sysvar() -> Result<Address, String> {
    from_base58(INSTRUCTIONS_SYSVAR).ok_or_else(|| "the instructions sysvar address is invalid".to_owned())
}

struct VerifyCall<'t> {
    issued_at: u64,
    check_accounts: Vec<Address>,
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
