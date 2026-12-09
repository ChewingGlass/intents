//! The bunker's `execute` as its data and accounts hold it: the optional relay fee, the compact
//! invocation, then the arguments that the text states and the owner's signature.

use sdp_intents_bunker_wire::Invocation;
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

/// Where the check's accounts start: after the bunker, the vault, the registry and the wallet
/// lookup, then for a paid execute after the payee and the mint, and the three token accounts of a
/// token fee.
const UNPAID_CHECK: usize = 4;
const SOL_FEE_CHECK: usize = 6;
const TOKEN_FEE_CHECK: usize = 9;
const PAYMENT_MINT: usize = 5;
const SYSTEM_PROGRAM: Address = Address([0; 32]);

pub struct CompactPayload<'a> {
    /// The relay fee in the mint at [`PAYMENT_MINT`], or `None` for an execute that pays no fee.
    pub relay_fee: Option<u64>,
    pub invocation: &'a [u8],
    /// The accounts of `begin_inner_intent`, which the invocation's references index.
    pub accounts: &'a [Address],
    /// The issue time, the lane, the nonce, the envelope and the owner's signature.
    pub authorization: &'a [u8],
}

pub fn compact_invocation(data: &[u8], accounts: &[Address]) -> Result<Option<Invocation>, String> {
    compact_payload(data, accounts)?
        .map(|payload| Invocation::decode(payload.invocation, payload.accounts).map_err(|error| error.to_string()))
        .transpose()
}

/// `None` for data that is not an `execute`.
pub fn compact_payload<'a>(data: &'a [u8], accounts: &'a [Address]) -> Result<Option<CompactPayload<'a>>, String> {
    let Some(rest) = data.strip_prefix(&instruction_discriminator("execute")[..]) else { return Ok(None) };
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

    Ok(Some(CompactPayload { relay_fee, invocation, accounts, authorization }))
}
