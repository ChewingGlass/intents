use alloc::vec::Vec;
use core::num::NonZeroU64;

use intents_bunker_text::offchain::SignedForm;
use intents_inner_intent::{InnerIntent, Pda, RentPolicy, SignedTextPolicy, REGISTRY};
use intents_owner_schemes::{Ed25519, OwnerScheme};
use intents_spec::Address as SpecAddress;
use pinocchio::error::ProgramError;
use pinocchio::sysvars::instructions::Instructions;
use pinocchio::{AccountView, Address, ProgramResult};

use crate::account::{scope_account, verifier_account, Identity, ScopeAccount, Wallet};
use crate::args::{Request, VerifyArgs};
use crate::error::VectorTextError;
use crate::passthrough::{Passthrough, SigningMode};
use crate::{cancel, compact, flow, pause, shape::Shape, signature_buffer, span, text, Deployment};

#[cfg(kani)]
mod proofs;

pub enum SignatureLocation {
    /// The signature ends the data of `Verify`.
    Inline(usize),
    /// The signature ends the data of `Verify`, or a signature buffer holds it for a transaction
    /// that cannot. A request names a buffer in the slot after its nonce account.
    InlineOrBuffer(usize),
}

/// Where one request holds its signature.
#[derive(Clone, Copy)]
pub(crate) enum HeldSignature {
    Inline(usize),
    Buffer(usize),
}

/// The account after the nonce slot of an intent.
const INTENT_BUFFER_SLOT: usize = 6;

impl SignatureLocation {
    /// Reads the data as a buffered request to find its nonce slot. Either location carries a
    /// signature of the same key over the same text, so the choice selects no other check.
    fn held_by(
        &self,
        verifier: &Address,
        accounts: &[AccountView],
        data: &[u8],
    ) -> Result<HeldSignature, ProgramError> {
        let size = match *self {
            Self::Inline(len) => return Ok(HeldSignature::Inline(len)),
            Self::InlineOrBuffer(size) => size,
        };
        let slot = match VerifyArgs::read(data, 0)?.invocation.is_empty() {
            true => cancel::BUFFER_SLOT,
            false => INTENT_BUFFER_SLOT,
        };
        let buffered = accounts.get(slot).is_some_and(|view| view.owned_by(verifier) && view.data_len() == size);

        Ok(match buffered {
            true => HeldSignature::Buffer(size),
            false => HeldSignature::Inline(size),
        })
    }
}

pub trait TextScheme {
    const KEY_LEN: usize;
    const SIGNATURE: SignatureLocation;

    fn expand(key: &[u8], added: &[u8]) -> ProgramResult;

    fn verify(key: &[u8], added: &[u8], envelope: &[u8], parts: &[&[u8]], signature: &[u8]) -> ProgramResult;
}

pub struct TextEd25519;

impl TextScheme for TextEd25519 {
    const KEY_LEN: usize = 32;
    const SIGNATURE: SignatureLocation = SignatureLocation::Inline(Ed25519::SIGNATURE_LEN);

    fn expand(_key: &[u8], added: &[u8]) -> ProgramResult {
        if !added.is_empty() {
            return Err(ProgramError::InvalidAccountData);
        }

        Ok(())
    }

    fn verify(key: &[u8], added: &[u8], envelope: &[u8], parts: &[&[u8]], signature: &[u8]) -> ProgramResult {
        Self::expand(key, added)?;
        let key = key.try_into().map_err(|_| ProgramError::InvalidAccountData)?;
        let form = SignedForm::parse(envelope).map_err(|_| ProgramError::InvalidInstructionData)?;
        let preamble = form.preamble(key, parts).map_err(|_| ProgramError::InvalidInstructionData)?;
        let message: Vec<&[u8]> = preamble.pieces().into_iter().chain(parts.iter().copied()).collect();

        Ed25519::verify(key, &message, signature).map_err(|_| VectorTextError::WrongSignature.into())
    }
}

pub fn expand<S: TextScheme>(deployment: &Deployment<'_>, vector: &AccountView) -> ProgramResult {
    let data = verifier_account(vector, deployment)?;
    let identity = Identity::read(&data, S::KEY_LEN)?;

    S::expand(identity.key, identity.added)
}

pub fn verify<S: TextScheme>(deployment: &Deployment<'_>, accounts: &[AccountView], data: &[u8]) -> ProgramResult {
    let held = S::SIGNATURE.held_by(deployment.verifier, accounts, data)?;
    let inline_len = match held {
        HeldSignature::Inline(len) => len,
        HeldSignature::Buffer(_) => 0,
    };

    match VerifyArgs::read(data, inline_len)?.request()? {
        Request::Intent(args) => verify_intent::<S>(deployment, accounts, args, held),
        Request::Cancel(args) => cancel::verify::<S>(deployment, accounts, args, held),
    }
}

fn verify_intent<S: TextScheme>(
    deployment: &Deployment<'_>,
    accounts: &[AccountView],
    args: VerifyArgs<'_>,
    held: HeldSignature,
) -> ProgramResult {
    let [vector, _message, sysvar, pause_account, registry, nonce_or_vector, remaining @ ..] = accounts else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let inputs = SignatureInputs::read(held, remaining)?;
    pause::require_running(deployment.verifier, pause_account)?;

    if registry.address() != &REGISTRY || !registry.executable() {
        return Err(ProgramError::IncorrectProgramId);
    }

    let wallet = Wallet::read(vector, deployment, S::KEY_LEN)?;
    let scope = scope_account(&wallet.scope()?, inputs.remaining)?;
    let steps = flow::Steps::read(args.invocation, scope.remaining)?;
    let instructions = Instructions::try_from(sysvar)?;
    let shape = Shape::check(&instructions, deployment, vector.address(), nonce_or_vector.address(), steps.count)?;
    let nonce = wallet.effective_nonce(shape.has_lane.then_some(nonce_or_vector))?;
    let operation = Operation::check(&shape, &wallet, steps.invocation, steps.first, steps.count == 1)?;
    let begun = operation.intent(deployment.vector, &shape, scope)?.begin_for_passed_span(
        args.issued_at,
        scope.check(vector, sysvar),
        operation.declared_outflow(),
    )?;
    let first = begun.text()?;
    let context = flow::Context {
        deployment,
        instructions: &instructions,
        wallet: &wallet,
        nonce: nonce_or_vector.address(),
        scope,
        vector,
        sysvar,
    };
    let first = flow::First { text: first, mode: operation.mode };
    let span = context.text(&steps, first, args.issued_at)?;
    let part = span.rendered;
    let relay = operation.relay.as_ref().or(span.relay.as_ref());
    let suffix;
    let paid_text;
    let parts: &[&[u8]] = if let Some(relay) = relay {
        let intent = core::str::from_utf8(part.as_ref()).map_err(|_| ProgramError::InvalidInstructionData)?;
        paid_text = text::vector_relay_message(intent, deployment.cluster, &nonce, relay.amount, relay.recipient)
            .ok_or(ProgramError::InvalidInstructionData)?;
        &[paid_text.as_bytes()]
    } else {
        suffix = text::vector_message_suffix(deployment.cluster, &nonce);
        &[part.as_ref(), suffix.as_bytes()]
    };

    let signature = OwnerSignature { envelope: args.envelope, inline: args.signature, buffer: inputs.buffer };

    signature.check::<S>(deployment, vector, parts)
}

pub(crate) struct OwnerSignature<'a> {
    pub(crate) envelope: &'a [u8],
    pub(crate) inline: &'a [u8],
    pub(crate) buffer: Option<Buffer<'a>>,
}

impl OwnerSignature<'_> {
    /// Checks the signature of the key in the verified `vector` account over `parts`. The intent path
    /// reads the account again after its CPI, because a CPI refuses a writable account that is borrowed.
    pub(crate) fn check<S: TextScheme>(
        &self,
        deployment: &Deployment<'_>,
        vector: &AccountView,
        parts: &[&[u8]],
    ) -> ProgramResult {
        let data = verifier_account(vector, deployment)?;

        self.check_identity::<S>(deployment, &Identity::read(&data, S::KEY_LEN)?, parts)
    }

    pub(crate) fn check_identity<S: TextScheme>(
        &self,
        deployment: &Deployment<'_>,
        identity: &Identity<'_>,
        parts: &[&[u8]],
    ) -> ProgramResult {
        match &self.buffer {
            Some(buffer) => {
                let signature = signature_buffer::signature(deployment.verifier, buffer.view, buffer.size)?;

                S::verify(identity.key, identity.added, self.envelope, parts, &signature)
            }
            None => S::verify(identity.key, identity.added, self.envelope, parts, self.inline),
        }
    }
}

pub(crate) struct Operation<'a> {
    accounts: &'a [AccountView],
    check: Vec<u8>,
    system: Address,
    pub(crate) mode: SigningMode,
    pub(crate) relay: Option<Relay>,
    end: span::EndCall,
}

pub(crate) struct Relay {
    pub(crate) amount: NonZeroU64,
    pub(crate) recipient: SpecAddress,
}

impl<'a> Operation<'a> {
    pub(crate) fn check(
        shape: &Shape<'_>,
        wallet: &Wallet<'_>,
        bytes: &[u8],
        accounts: &'a [AccountView],
        allow_relay: bool,
    ) -> Result<Self, ProgramError> {
        let [payer, rent, _, _, _, _, _, _, indexed @ ..] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };
        let pays_fee = [wallet.address(), wallet.system()].contains(&payer.address());
        if pays_fee || rent.address() == wallet.address() {
            return Err(ProgramError::InvalidArgument);
        }

        let passthrough = Passthrough::try_from(shape.operation.get_instruction_data())?;
        let invocation = compact::decode(bytes, accounts)?;
        let passed = invocation.passed_span().map_err(|_| ProgramError::InvalidInstructionData)?;
        let terms = span::Terms {
            count: passed.call_count(),
            writes: passed.writes(),
            payer: payer.address(),
            rent_payer: rent.address(),
            allow_relay,
        };
        let span = span::build(shape, passthrough, indexed, wallet, terms)?;
        let check =
            compact::expand(&passed, accounts, &span.instructions, span.mode, shape.operation.get_program_id())?;

        let relay = span.fee.map(|amount| Relay { amount, recipient: SpecAddress(payer.address().to_bytes()) });

        Ok(Self { accounts, check, system: *wallet.system(), mode: span.mode, relay, end: span.end })
    }

    /// The relay fee that the guard counts as an outflow of the span.
    pub(crate) fn declared_outflow(&self) -> Option<NonZeroU64> {
        self.relay.as_ref().map(|relay| relay.amount)
    }

    pub(crate) fn intent<'b>(
        &'b self,
        program: &'b Address,
        shape: &Shape<'_>,
        scope: ScopeAccount<'_>,
    ) -> Result<InnerIntent<'b>, ProgramError> {
        let [payer, _, _, _, _, _, scratch, ..] = self.accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };
        let pda = Pda::new(self.system, program);
        let intent =
            InnerIntent::as_pda(self.accounts, &self.check, pda, SignedTextPolicy::PdaBook, RentPolicy::SignedByOwner)?;
        self.end.check_accounts(&shape.operation, [payer, scratch], intent.guarded_accounts()?, scope)?;

        Ok(intent)
    }
}

pub(crate) struct Buffer<'a> {
    view: &'a AccountView,
    size: usize,
}

pub(crate) struct SignatureInputs<'a> {
    pub(crate) remaining: &'a [AccountView],
    pub(crate) buffer: Option<Buffer<'a>>,
}

impl<'a> SignatureInputs<'a> {
    pub(crate) fn read(held: HeldSignature, accounts: &'a [AccountView]) -> Result<Self, ProgramError> {
        match held {
            HeldSignature::Inline(_) => Ok(Self { remaining: accounts, buffer: None }),
            HeldSignature::Buffer(size) => {
                let (view, remaining) = accounts.split_first().ok_or(ProgramError::NotEnoughAccountKeys)?;

                Ok(Self { remaining, buffer: Some(Buffer { view, size }) })
            }
        }
    }
}
