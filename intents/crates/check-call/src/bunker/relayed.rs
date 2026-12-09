//! A bunker transaction as a relayer reads it from the wire: an optional `open`, then one
//! `execute`, beside ComputeBudget instructions. The Kora gateway and a relayer's wallet read it with
//! [`RelayedCall::parse`], so both admit the same shape. The bunker checks the text and the
//! signature onchain.

use sdp_intents_planner::{Instruction, Transaction};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

use super::compact::{length_prefixed, SignatureSource};
use super::execute_accounts::{
    BUNKER, PAYMENT_MINT, PAYMENT_RECIPIENT, SIGNATURE_BUFFER, TOKEN_DESTINATION, TOKEN_PROGRAM, TOKEN_SOURCE, VAULT,
};
use super::{addresses, OwnerSignatureBuf, RelayTokenAccounts, BUNKER_PROGRAM, SYSTEM_PROGRAM};

/// The bunker that the execute runs, its payment, and the owner's signature that ends its data.
/// `unsigned_len` is where the owner's envelope and signature start in the execute's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayedCall {
    pub open: Option<RelayedOpen>,
    pub bunker: Address,
    pub vault: Address,
    pub payment: Option<RelayedPayment>,
    pub signature: RelayedSignature,
    pub unsigned_len: usize,
}

/// The owner's signature of a relayed execute: in its data, or in the signature buffer that it
/// names. A transaction before the execute writes the buffer (`super::signature_buffer`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelayedSignature {
    Args(OwnerSignatureBuf),
    Buffer { buffer: Address },
}

/// An `open` of the executed bunker, by the account that pays for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayedOpen {
    pub payer: Address,
    pub owner: Address,
}

/// The relay fee of a paid `execute`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayedPayment {
    pub amount: u64,
    pub recipient: Address,
    pub mint: Address,
    pub token_accounts: Option<RelayTokenAccounts>,
}

impl RelayedCall {
    /// An `open` must open the bunker that the execute runs.
    pub fn parse(transaction: &Transaction) -> Result<Self, String> {
        let instructions: Vec<&Instruction> =
            transaction.instructions.iter().filter(|instruction| !instruction.is_budget()).collect();
        let (open, execute) = match instructions.as_slice() {
            [execute] => (None, *execute),
            [open, execute] => (Some(read_open(open)?), *execute),
            _ => return Err("a bunker relay holds an optional open and one execute".to_owned()),
        };

        let account = |position: usize| execute.accounts.get(position).map(|meta| meta.address);
        let (Some(bunker), Some(vault)) = (account(BUNKER), account(VAULT)) else {
            return Err("the execute names no bunker".to_owned());
        };

        if execute.program != BUNKER_PROGRAM {
            return Err("the execute calls another program than the bunker".to_owned());
        }

        if let Some(open) = &open {
            let opened = addresses(&open.owner)?;

            if opened.bunker != bunker || opened.vault != vault {
                return Err("the open must belong to the executed bunker".to_owned());
            }
        }

        let fee_option = execute
            .data
            .strip_prefix(&instruction_discriminator("execute")[..])
            .ok_or("the instruction is no bunker execute")?;
        let relay_fee = match fee_option.split_first() {
            Some((0, _)) => None,
            Some((1, amount)) => Some(amount.first_chunk::<8>().map(|amount| u64::from_le_bytes(*amount))),
            _ => return Err("the execute has no relay fee option".to_owned()),
        };
        let payment = match relay_fee {
            None => None,
            Some(amount) => {
                let (Some(amount), Some(recipient), Some(mint)) =
                    (amount, account(PAYMENT_RECIPIENT), account(PAYMENT_MINT))
                else {
                    return Err("the paid execute has no payment".to_owned());
                };

                let token_accounts = match mint == SYSTEM_PROGRAM {
                    true => None,
                    false => {
                        let [Some(source), Some(destination), Some(token_program)] =
                            [TOKEN_SOURCE, TOKEN_DESTINATION, TOKEN_PROGRAM].map(account)
                        else {
                            return Err("the token relay has no payment accounts".to_owned());
                        };

                        Some(RelayTokenAccounts { source, destination, token_program })
                    }
                };

                Some(RelayedPayment { amount, recipient, mint, token_accounts })
            }
        };

        let fixed = if payment.is_some() { 17 } else { 9 };
        let unsigned_len = signed_tail_start(&execute.data, fixed)?;
        let (_, source) =
            execute.data.get(unsigned_len..).and_then(length_prefixed).ok_or("the execute's envelope is truncated")?;
        let signature = match SignatureSource::parse(source)? {
            SignatureSource::Args(signature) => RelayedSignature::Args(signature.to_buf()),
            SignatureSource::Buffer => RelayedSignature::Buffer {
                buffer: account(SIGNATURE_BUFFER).ok_or("the execute names no signature buffer")?,
            },
        };

        Ok(Self { open, bunker, vault, payment, signature, unsigned_len })
    }
}

/// Where the owner's envelope starts: after the discriminator and the fee option (`fixed`), the invocation,
/// the start, the lane, and the nonce.
fn signed_tail_start(data: &[u8], fixed: usize) -> Result<usize, String> {
    let invocation =
        data.get(fixed..).and_then(|rest| rest.first_chunk::<4>()).ok_or("the execute has no invocation")?;
    let invocation = usize::try_from(u32::from_le_bytes(*invocation)).map_err(|error| error.to_string())?;
    let stated = 4 + 8 + 1 + 32;

    fixed
        .checked_add(stated)
        .and_then(|start| start.checked_add(invocation))
        .filter(|start| *start <= data.len())
        .ok_or_else(|| "the execute is shorter than its arguments".to_owned())
}

/// The owner kind and the signature after the owner's envelope, which end the open's data.
fn owner_signature(tail: &[u8]) -> Result<OwnerSignatureBuf, String> {
    let (_, rest) = length_prefixed(tail).ok_or("the execute's envelope is truncated")?;
    let ([kind], rest) = rest.split_first_chunk::<1>().ok_or("the execute has no owner kind")?;
    let (signature, rest) = length_prefixed(rest).ok_or("the owner's signature is truncated")?;

    match rest.is_empty() {
        true => Ok(OwnerSignatureBuf::new(*kind, signature.to_vec())),
        false => Err("the owner's signature does not end the execute".to_owned()),
    }
}

/// `open` with the owner, its kind, then the owner's envelope and signature as its data, paid by its
/// first account.
fn read_open(open: &Instruction) -> Result<RelayedOpen, String> {
    let refused = || "only a bunker open may precede the execute".to_owned();
    let args = open.data.strip_prefix(&instruction_discriminator("open")[..]).ok_or_else(refused)?;
    let (owner, rest) = args.split_first_chunk::<32>().ok_or_else(refused)?;
    let (_kind, signed) = rest.split_first().ok_or_else(refused)?;
    owner_signature(signed).map_err(|_| refused())?;
    let payer = open.accounts.first().map(|meta| meta.address);

    match (open.program == BUNKER_PROGRAM, payer) {
        (true, Some(payer)) => Ok(RelayedOpen { payer, owner: Address(*owner) }),
        _ => Err(refused()),
    }
}
