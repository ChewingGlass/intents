//! Reads the unsigned Vector transaction that the service prepares with a text: `[Verify] [Advance]
//! [Passthrough]`, as `intents_check_call::vector::VectorTransaction` builds it. The steps that the
//! review renders are the steps that the registry's check renders from the same bytes.

use std::num::NonZeroU64;

use intents_check_call::vector::{pause_address, signature_buffer, VectorWallet};
use intents_owner_schemes::SignatureLocation;
use intents_planner::{json::from_base58, AccountMeta, Instruction, LandedCall, Transaction};
use intents_spec::invocation::direct_args::DirectArgsView;
use intents_spec::invocation::execute_args::ExecuteArgsView;
use intents_spec::{Address, EXECUTE, REGISTRY_PROGRAM};
use intents_vector_text::args::VerifyRequestV2;

use crate::request_documents::error;

const INSTRUCTIONS_SYSVAR: &str = "Sysvar1nstructions1111111111111111111111111";
const SYSTEM_TRANSFER: [u8; 4] = [2, 0, 0, 0];
/// The `VerifyRequestV2` head, after the tag of `Verify`.
const VERIFY_HEAD: core::ops::Range<usize> = 1..8;

/// What the review knows before it reads the transaction: the wallet from the chain.
pub(crate) struct VectorLayout<'a> {
    pub(crate) core: Address,
    pub(crate) wallet: &'a VectorWallet<'a>,
    /// The only key whose signature buffer an ML-DSA-44 `Verify` may name.
    pub(crate) signature_writer: Option<Address>,
}

/// What the transaction does: the steps that the text states, and the terms around them.
pub(crate) struct VectorOperation<'t> {
    pub(crate) steps: Vec<LandedCall<'t>>,
    /// The registry part of the text, as `Verify` holds it.
    pub(crate) text: &'t str,
    pub(crate) issued_at: u64,
    pub(crate) expires_at: u64,
    /// The address that signs the calls: the Vector account or its system wallet.
    pub(crate) authority: Address,
    pub(crate) relay_lamports: Option<NonZeroU64>,
    /// The account that pays each step's rent.
    pub(crate) rent_payer: Address,
}

/// The parts of `Verify` after its fixed accounts.
struct VerifyCall<'t> {
    request: VerifyRequestV2,
    text: &'t str,
    direct: &'t [u8],
    tail: Vec<Address>,
}

/// A call inside `Passthrough`.
struct InnerCall<'t> {
    program: Address,
    accounts: &'t [AccountMeta],
    data: &'t [u8],
}

/// The calls of a `Passthrough`, and whether they sign as the system wallet.
struct InnerCalls<'t> {
    system_mode: bool,
    calls: Vec<InnerCall<'t>>,
}

impl VectorLayout<'_> {
    pub(crate) fn read<'t>(&self, transaction: &'t Transaction) -> Result<VectorOperation<'t>, String> {
        let calls: Vec<&Instruction> = transaction.instructions.iter().filter(|ix| !ix.is_budget()).collect();
        let [verify, advance, passthrough] = calls.as_slice() else {
            return Err("the transaction is not one Vector Verify, Advance and Passthrough".to_owned());
        };

        self.check_advance(advance)?;
        let verified = self.verify_call(verify)?;
        let inner = self.passthrough_calls(passthrough)?;

        match verified.request {
            VerifyRequestV2::Execute { .. } if inner.system_mode => self.execute(&verified, &inner.calls, transaction),
            VerifyRequestV2::Direct { .. } => self.direct(&verified, &inner, transaction),
            VerifyRequestV2::Execute { .. }
            | VerifyRequestV2::Cancel { .. }
            | VerifyRequestV2::RelayedCancel { .. } => {
                Err("the Verify is neither an intent of execute nor a direct op".to_owned())
            }
        }
    }

    /// The steps of the one `execute`, which signs as the system wallet.
    fn execute<'t>(
        &self,
        verified: &VerifyCall<'t>,
        inner: &[InnerCall<'t>],
        transaction: &Transaction,
    ) -> Result<VectorOperation<'t>, String> {
        let [call] = inner else { return Err("the Passthrough holds another call than one execute".to_owned()) };
        let args = call.data.strip_prefix(&EXECUTE[..]).filter(|_| call.program == REGISTRY_PROGRAM);
        let args = ExecuteArgsView::parse(args.ok_or("the Passthrough holds another call than execute")?);
        let args = args.map_err(error)?;
        let accounts: Vec<Address> = call.accounts.iter().map(|meta| meta.address).collect();
        let [fee_payer, rent_payer, _, remaining @ ..] = accounts.as_slice() else {
            return Err("the execute has too few accounts".to_owned());
        };
        let system = self.wallet.addresses.system;
        let principal = args.principal.and_then(|slot| remaining.get(slot.position()));
        if *fee_payer != transaction.fee_payer || principal != Some(&system) {
            return Err(
                "the execute names another fee payer or principal than the transaction and the wallet".to_owned()
            );
        }

        let relay_lamports = match args.relay_fee {
            None => None,
            Some(fee) => Some(NonZeroU64::new(fee).ok_or("the execute pays a relay fee of zero")?),
        };

        Ok(VectorOperation {
            steps: LandedCall::parse(call.data, &accounts).map_err(error)?,
            text: verified.text,
            issued_at: args.issued_at,
            expires_at: args.expires_at,
            authority: system,
            relay_lamports,
            rent_payer: *rent_payer,
        })
    }

    /// The step of a direct op, which `Verify` holds, and its built instructions with the transfer of
    /// a relay fee last.
    fn direct<'t>(
        &self,
        verified: &VerifyCall<'t>,
        inner: &InnerCalls<'t>,
        transaction: &Transaction,
    ) -> Result<VectorOperation<'t>, String> {
        let args = DirectArgsView::parse(verified.direct).map_err(error)?;
        let addresses = self.wallet.addresses;
        let vector_mode = inner.calls.iter().all(|call| call.program == self.core);
        let authority = match (inner.system_mode, vector_mode) {
            (false, true) => addresses.vector,
            (true, false) => addresses.system,
            _ => return Err("the Passthrough signing mode does not match its calls".to_owned()),
        };
        let relay_lamports = args.relay_fee.and_then(NonZeroU64::new);
        if args.relay_fee.is_some() && relay_payment(&inner.calls, addresses.system, transaction) != relay_lamports {
            return Err(
                "the relay payment is not one System transfer of the fee from the wallet to the fee payer".to_owned()
            );
        }

        let step = LandedCall::direct(args.step, args.expires_at, authority, &verified.tail, args.labels);

        Ok(VectorOperation {
            steps: vec![step.map_err(error)?],
            text: verified.text,
            issued_at: args.issued_at,
            expires_at: args.expires_at,
            authority,
            relay_lamports,
            rent_payer: authority,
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

    fn verify_call<'t>(&self, verify: &'t Instruction) -> Result<VerifyCall<'t>, String> {
        let wallet = self.wallet;
        let vector = wallet.addresses.vector;
        let addresses: Vec<Address> = verify.accounts.iter().map(|meta| meta.address).collect();
        let [account, _message, instructions, nonce, rest @ ..] = addresses.as_slice() else {
            return Err("the Verify has too few accounts".to_owned());
        };

        if verify.program != wallet.verifier || *account != vector || *instructions != sysvar()? || *nonce != vector {
            return Err("the Verify names another wallet, verifier or nonce".to_owned());
        }

        let head = verify.data.get(VERIFY_HEAD).and_then(|head| bytemuck::checked::try_from_bytes(head).ok());
        let head = head.filter(|_| verify.data.first() == Some(&0));
        let request: VerifyRequestV2 = *head.ok_or("the Verify has no request head")?;
        let (text_len, direct_len) = match request {
            VerifyRequestV2::Execute { envelope_len, text_len, .. } if envelope_len.get() == 0 => (text_len.get(), 0),
            VerifyRequestV2::Direct { envelope_len, text_len, direct_len } if envelope_len.get() == 0 => {
                (text_len.get(), direct_len.get())
            }
            VerifyRequestV2::Execute { .. }
            | VerifyRequestV2::Direct { .. }
            | VerifyRequestV2::Cancel { .. }
            | VerifyRequestV2::RelayedCancel { .. } => {
                return Err("the Verify is not an unsigned text verification".to_owned())
            }
        };
        let after_head = verify.data.get(VERIFY_HEAD.end..).unwrap_or_default();
        let (text, direct) = after_head.split_at_checked(usize::from(text_len)).ok_or("the Verify text is short")?;
        if direct.len() != usize::from(direct_len) {
            return Err("the unsigned Verify holds bytes after its arguments".to_owned());
        }

        Ok(VerifyCall {
            request,
            text: core::str::from_utf8(text).map_err(error)?,
            direct,
            tail: signature_location(wallet, self.signature_writer.as_ref(), rest)?.to_vec(),
        })
    }

    fn passthrough_calls<'t>(&self, passthrough: &'t Instruction) -> Result<InnerCalls<'t>, String> {
        let malformed = || "the Passthrough is malformed".to_owned();
        let (fixed, mut metas) = passthrough.accounts.split_at_checked(2).ok_or_else(malformed)?;
        let fixed: Vec<Address> = fixed.iter().map(|meta| meta.address).collect();
        if passthrough.program != self.core || fixed != [sysvar()?, self.wallet.addresses.vector] {
            return Err("the Passthrough names another program or wallet".to_owned());
        }

        let (head, mut data) = passthrough.data.split_first_chunk::<4>().ok_or_else(malformed)?;
        let &[1, 1, system_mode @ (0 | 1), count] = head else { return Err(malformed()) };

        let mut calls = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let (&[accounts, low, high], rest) = data.split_first_chunk::<3>().ok_or_else(malformed)?;
            let len = usize::from(u16::from_le_bytes([low, high]));
            let (call_data, rest) = rest.split_at_checked(len).ok_or_else(malformed)?;
            let (program, rest_metas) = metas.split_first().ok_or_else(malformed)?;
            let (accounts, rest_metas) = rest_metas.split_at_checked(usize::from(accounts)).ok_or_else(malformed)?;
            calls.push(InnerCall { program: program.address, accounts, data: call_data });
            (data, metas) = (rest, rest_metas);
        }

        match data.is_empty() && metas.is_empty() {
            true => Ok(InnerCalls { system_mode: system_mode == 1, calls }),
            false => Err(malformed()),
        }
    }
}

/// The fee of the System transfer that ends a direct op, from the system wallet to the fee payer.
fn relay_payment(calls: &[InnerCall<'_>], system: Address, transaction: &Transaction) -> Option<NonZeroU64> {
    let payment = calls.last()?;
    let accounts: Vec<Address> = payment.accounts.iter().map(|meta| meta.address).collect();
    let amount = payment.data.strip_prefix(&SYSTEM_TRANSFER).and_then(|amount| <[u8; 8]>::try_from(amount).ok());

    amount
        .map(u64::from_le_bytes)
        .and_then(NonZeroU64::new)
        .filter(|_| payment.program == Address::default() && accounts == [system, transaction.fee_payer])
}

/// The tail of `Verify`, which starts with the registry program. The pause and the registry come
/// before it. An ML-DSA-44 `Verify` holds its signature inline, or first names the signature buffer
/// of `writer`.
fn signature_location<'a>(
    wallet: &VectorWallet<'_>,
    writer: Option<&Address>,
    rest: &'a [Address],
) -> Result<&'a [Address], String> {
    let buffered = match (wallet.scheme.signature(), writer) {
        (SignatureLocation::Inline(_), _) | (SignatureLocation::InlineOrBuffer(_), None) => None,
        (SignatureLocation::InlineOrBuffer(_), Some(writer)) => Some(signature_buffer(&wallet.verifier, writer)?),
    };
    let registry_accounts = [pause_address(&wallet.verifier)?, REGISTRY_PROGRAM];
    let tail = buffered.and_then(|buffer| rest.strip_prefix(&[buffer][..])).unwrap_or(rest);

    tail.strip_prefix(&registry_accounts[..]).filter(|tail| tail.first() == Some(&REGISTRY_PROGRAM)).ok_or_else(|| {
        "the Verify names another signature buffer or pause, or its tail does not start with the registry".to_owned()
    })
}

fn sysvar() -> Result<Address, String> {
    from_base58(INSTRUCTIONS_SYSVAR).ok_or_else(|| "the instructions sysvar address is invalid".to_owned())
}
