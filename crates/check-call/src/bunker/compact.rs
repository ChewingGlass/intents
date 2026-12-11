//! The bunker's `execute` as its data and accounts hold it: the vault's index, the optional relay
//! fee, the compact invocation, then the arguments that the text states and the owner's signature.

use sdp_intents_bunker_wire::Invocation;
use sdp_intents_owner_schemes::OwnerSignature;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

/// The positions of an execute's accounts: the bunker, the vault, the registry, the owner's key
/// account, the signature buffer and the program's pause. A paid execute then names the payee and
/// the mint, and a token fee also its source, destination and token program. The check's accounts
/// follow.
pub mod execute_accounts {
    pub const BUNKER: usize = 0;
    pub const VAULT: usize = 1;
    pub const REGISTRY: usize = 2;
    pub const OWNER_KEY: usize = 3;
    pub const SIGNATURE_BUFFER: usize = 4;
    pub const PAUSE: usize = 5;
    pub const PAYMENT_RECIPIENT: usize = 6;
    pub const PAYMENT_MINT: usize = 7;
    pub const TOKEN_SOURCE: usize = 8;
    pub const TOKEN_DESTINATION: usize = 9;
    pub const TOKEN_PROGRAM: usize = 10;
    /// Where the check's accounts start without a fee, with a SOL fee, and with a token fee.
    pub const UNPAID_CHECK: usize = 6;
    pub const SOL_FEE_CHECK: usize = 8;
    pub const TOKEN_FEE_CHECK: usize = 11;
}

use execute_accounts::{PAYMENT_MINT, SOL_FEE_CHECK, TOKEN_FEE_CHECK, UNPAID_CHECK};

const SYSTEM_PROGRAM: Address = Address([0; 32]);

pub struct CompactPayload<'a> {
    /// The index of the vault that runs the intent, at [`execute_accounts::VAULT`].
    pub vault_index: u8,
    /// The relay fee in the mint at [`PAYMENT_MINT`], or `None` for an execute that pays no fee.
    pub relay_fee: Option<u64>,
    pub invocation: &'a [u8],
    /// The accounts of `begin_inner_intent`, which the invocation's references index.
    pub accounts: &'a [Address],
    /// The issue time, the lane, the nonce, the envelope and the owner's signature.
    pub authorization: &'a [u8],
}

/// The arguments of [`CompactPayload::authorization`]: what the text states, then the owner's
/// envelope and signature.
pub struct SignedArguments<'a> {
    pub issued_at: u64,
    pub lane: u8,
    pub nonce: [u8; 32],
    pub envelope: &'a [u8],
    pub signature: SignatureSource<'a>,
}

/// Where an execute takes the owner's signature: from its data, or from the signature buffer at
/// [`execute_accounts::SIGNATURE_BUFFER`] (`super::signature_buffer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureSource<'a> {
    Args(OwnerSignature<'a>),
    Buffer,
}

/// The bytes of the args of the bunker's `OwnerSignatureSource` that start each variant.
pub(crate) const SIGNATURE_IN_ARGS: u8 = 0;
pub(crate) const SIGNATURE_IN_BUFFER: u8 = 1;

impl<'a> SignatureSource<'a> {
    /// The source that ends an execute's data, after the owner's envelope.
    pub(crate) fn parse(tail: &'a [u8]) -> Result<Self, String> {
        match tail.split_first() {
            Some((&SIGNATURE_IN_ARGS, rest)) => {
                let ([kind], rest) = rest.split_first_chunk::<1>().ok_or("the execute has no owner kind")?;
                let (signature, rest) = length_prefixed(rest).ok_or("the owner's signature is truncated")?;

                match rest.is_empty() {
                    true => Ok(Self::Args(OwnerSignature::new(*kind, signature))),
                    false => Err("the owner's signature does not end the execute".to_owned()),
                }
            }
            Some((&SIGNATURE_IN_BUFFER, [])) => Ok(Self::Buffer),
            _ => Err("the execute has no owner signature or buffer".to_owned()),
        }
    }

    /// The signature in the execute's data, or `None` when the execute reads it from a buffer.
    pub fn in_args(&self) -> Option<OwnerSignature<'a>> {
        match self {
            Self::Args(signature) => Some(*signature),
            Self::Buffer => None,
        }
    }
}

impl<'a> CompactPayload<'a> {
    pub fn signed(&self) -> Result<SignedArguments<'a>, String> {
        let (issued_at, rest) = self.authorization.split_first_chunk::<8>().ok_or("the execute has no issue time")?;
        let ([lane], rest) = rest.split_first_chunk::<1>().ok_or("the execute has no lane")?;
        let (nonce, rest) = rest.split_first_chunk::<32>().ok_or("the execute has no nonce")?;
        let (envelope, rest) = length_prefixed(rest).ok_or("the execute's envelope is truncated")?;

        Ok(SignedArguments {
            issued_at: u64::from_le_bytes(*issued_at),
            lane: *lane,
            nonce: *nonce,
            envelope,
            signature: SignatureSource::parse(rest)?,
        })
    }
}

/// A slice after its `u32` length, and the bytes after it.
pub(crate) fn length_prefixed(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<4>()?;

    rest.split_at_checked(usize::try_from(u32::from_le_bytes(*length)).ok()?)
}

pub fn compact_invocation(data: &[u8], accounts: &[Address]) -> Result<Option<Invocation>, String> {
    compact_payload(data, accounts)?
        .map(|payload| Invocation::decode(payload.invocation, payload.accounts).map_err(|error| error.to_string()))
        .transpose()
}

/// `None` for data that is not an `execute`.
pub fn compact_payload<'a>(data: &'a [u8], accounts: &'a [Address]) -> Result<Option<CompactPayload<'a>>, String> {
    let Some(rest) = data.strip_prefix(&instruction_discriminator("execute")[..]) else { return Ok(None) };
    let (&vault_index, rest) = rest.split_first().ok_or("the execute has no vault index")?;
    let (relay_fee, rest) = match rest.split_first() {
        Some((0, rest)) => (None, rest),
        Some((1, rest)) => {
            let (amount, rest) = rest.split_first_chunk::<8>().ok_or("the relay fee is truncated")?;

            (Some(u64::from_le_bytes(*amount)), rest)
        }
        _ => return Err("the execute has no relay fee option".to_owned()),
    };
    let first_account = match relay_fee {
        None => UNPAID_CHECK,
        Some(_) if accounts.get(PAYMENT_MINT).ok_or("the payment has no mint account")? == &SYSTEM_PROGRAM => {
            SOL_FEE_CHECK
        }
        Some(_) => TOKEN_FEE_CHECK,
    };
    let (length, bytes) = rest.split_first_chunk::<4>().ok_or("the invocation has no length")?;
    let length = usize::try_from(u32::from_le_bytes(*length)).map_err(|_| "the invocation is too large")?;
    let (invocation, authorization) = bytes.split_at_checked(length).ok_or("the invocation ends early")?;
    let accounts = accounts.get(first_account..).ok_or("the invocation has no check accounts")?;

    Ok(Some(CompactPayload { vault_index, relay_fee, invocation, accounts, authorization }))
}
