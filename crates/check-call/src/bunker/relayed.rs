//! A bunker transaction as a relayer reads it from the wire: an optional `open`, then one
//! `execute`, beside ComputeBudget instructions, or one `open` alone ([`LoneOpen`]). The Kora gateway
//! and a relayer's wallet read it with [`RelayedCall::parse`], so both admit the same shape. The
//! bunker checks the text and the signature onchain.

use sdp_intents_planner::{Instruction, Transaction};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::Address;

use super::compact::{length_prefixed, SignatureSource};
use super::execute_accounts::{
    BUNKER, PAYMENT_MINT, PAYMENT_RECIPIENT, SIGNATURE_BUFFER, TOKEN_DESTINATION, TOKEN_PROGRAM, TOKEN_SOURCE, VAULT,
};
use super::{is_canonical_open, open_text, BunkerOpen, Ed25519, OwnerKind, SignedForm, SignedOpen, TextSignature};
use super::{BunkerAddresses, OwnerSignatureBuf, RelayTokenAccounts, BUNKER_PROGRAM, OPEN_CREATE_KEY, SYSTEM_PROGRAM};
use sdp_intents_message::WireMessage;
use sdp_intents_owner_schemes::OwnerSignature;

/// The bunker that the execute runs, its payment, and the owner's signature that ends its data.
/// `unsigned_len` is where the owner's envelope and signature start in the execute's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayedCall {
    pub open: Option<RelayedOpen>,
    pub bunker: Address,
    pub vault: Address,
    pub vault_index: u8,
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

/// An `open` of the executed bunker, by the account that pays for it. The create key signs it and
/// seeds the bunker's address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayedOpen {
    pub payer: Address,
    pub create_key: Address,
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
    /// An `open` must open the bunker and the vault that the execute runs.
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
            let opened = BunkerAddresses::opened_by(&open.create_key)?;

            if opened.bunker != bunker || opened.vault != vault {
                return Err("the open must belong to the executed bunker".to_owned());
            }
        }

        let args = execute
            .data
            .strip_prefix(&instruction_discriminator("execute")[..])
            .ok_or("the instruction is no bunker execute")?;
        let (&vault_index, fee_option) = args.split_first().ok_or("the execute has no vault index")?;
        if BunkerAddresses::of(bunker, vault_index)?.vault != vault {
            return Err("the execute's vault is not the vault of its index".to_owned());
        }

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

        let fixed = if payment.is_some() { 18 } else { 10 };
        let unsigned_len = signed_tail_start(&execute.data, fixed)?;
        let (_, source) =
            execute.data.get(unsigned_len..).and_then(length_prefixed).ok_or("the execute's envelope is truncated")?;
        let signature = match SignatureSource::parse(source)? {
            SignatureSource::Args(signature) => RelayedSignature::Args(signature.to_buf()),
            SignatureSource::Buffer => RelayedSignature::Buffer {
                buffer: account(SIGNATURE_BUFFER).ok_or("the execute names no signature buffer")?,
            },
        };

        Ok(Self { open, bunker, vault, vault_index, payment, signature, unsigned_len })
    }
}

/// A transaction of one `open` beside ComputeBudget instructions, with the owner's signed tail. A
/// relayer pays for it only when it is the canonical open of the owner that the caller approved
/// (`super::is_canonical_open`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoneOpen<'a> {
    pub open: RelayedOpen,
    pub signed: SignedOpen<'a>,
}

impl<'a> LoneOpen<'a> {
    /// `None` for a transaction that is not one `open`. An open that does not parse fails.
    pub fn parse(transaction: &'a Transaction) -> Result<Option<Self>, String> {
        let instructions: Vec<&Instruction> =
            transaction.instructions.iter().filter(|instruction| !instruction.is_budget()).collect();
        let [open] = instructions.as_slice() else { return Ok(None) };
        if !open.data.starts_with(&instruction_discriminator("open")) {
            return Ok(None);
        }

        let relayed = read_open(open)?;
        let signed = signed_open(open).ok_or("the open's signed tail does not parse")?;

        Ok(Some(Self { open: relayed, signed }))
    }

    /// The open that this one states, whose canonical transaction the relayer compares with it.
    pub fn bunker_open(&self) -> BunkerOpen<'a> {
        BunkerOpen { create_key: self.open.create_key, owner: self.open.owner, signed: self.signed }
    }

    /// The bunker and vault 0 that this open opens, once it is the open that its owner signed. It
    /// must be the canonical open that the fee payer pays (`is_canonical_open`, as Kora checks it),
    /// so it has no signer but the fee payer and the create key. Its Ed25519 signature must sign the
    /// open text of a named cluster, because a relayer does not know which cluster the bunker
    /// program builds for. An ML-DSA-44 key needs its key account, so such an open fails here.
    pub fn signed_by_owner(&self, wire: &WireMessage, transaction: &Transaction) -> Result<BunkerAddresses, String> {
        let create_key = self.open.create_key;
        if !is_canonical_open(wire, transaction.fee_payer, &self.bunker_open())?
            || transaction.signers() != [transaction.fee_payer, create_key]
        {
            return Err("the lone open is not the canonical open of its owner".to_owned());
        }

        if self.signed.kind != OwnerKind::Ed25519 {
            return Err("only an Ed25519 owner's lone open is checked".to_owned());
        }

        let owner = self.open.owner;
        let signature = self.signed.signature;
        let signs_open_text = |cluster: &str| {
            let text = open_text(&create_key, cluster).ok()?;
            let message = signature.message(&owner, &text).ok()?;

            signature.signature.verify::<Ed25519>(&owner.0, &[&message]).ok()
        };
        if !sdp_intents_spec::cluster::names().any(|cluster| signs_open_text(cluster).is_some()) {
            return Err("the owner's signature does not sign the open text".to_owned());
        }

        BunkerAddresses::opened_by(&create_key)
    }
}

/// The owner's kind, envelope and signature that end the data of `open`, in place.
fn signed_open(open: &Instruction) -> Option<SignedOpen<'_>> {
    let args = open.data.strip_prefix(&instruction_discriminator("open")[..])?;
    let (_owner, rest) = args.split_first_chunk::<32>()?;
    let ([kind], rest) = rest.split_first_chunk::<1>()?;
    let (envelope, rest) = length_prefixed(rest)?;
    let ([signature_kind], rest) = rest.split_first_chunk::<1>()?;
    let (signature, rest) = length_prefixed(rest)?;
    let kind = OwnerKind::try_from(*kind).ok().filter(|kind| kind.get() == *signature_kind && rest.is_empty())?;
    let form = SignedForm::parse(envelope).ok()?;

    Some(SignedOpen {
        kind,
        signature: TextSignature { signature: OwnerSignature::new(*signature_kind, signature), form },
    })
}

/// Where the owner's envelope starts: after the discriminator, the vault's index and the fee option
/// (`fixed`), the invocation, the start, the lane, and the nonce.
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
/// first account and signed by the create key after it.
fn read_open(open: &Instruction) -> Result<RelayedOpen, String> {
    let refused = || "only a bunker open may precede the execute".to_owned();
    let args = open.data.strip_prefix(&instruction_discriminator("open")[..]).ok_or_else(refused)?;
    let (owner, rest) = args.split_first_chunk::<32>().ok_or_else(refused)?;
    let (_kind, signed) = rest.split_first().ok_or_else(refused)?;
    owner_signature(signed).map_err(|_| refused())?;
    let payer = open.accounts.first().map(|meta| meta.address);
    let create_key = open.accounts.get(OPEN_CREATE_KEY).filter(|meta| meta.role.signer()).map(|meta| meta.address);

    match (open.program == BUNKER_PROGRAM, payer, create_key) {
        (true, Some(payer), Some(create_key)) => Ok(RelayedOpen { payer, create_key, owner: Address(*owner) }),
        _ => Err(refused()),
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_planner::AccountMeta;
    use sdp_intents_spec::AccountRole;

    use super::super::{open_instruction, BunkerOpen, OwnerKind, SignedOpen, TextSignature};
    use super::*;

    const PAYER: Address = Address([2; 32]);
    const CREATE_KEY: Address = Address([5; 32]);

    fn open() -> Instruction {
        let signature = [7; 64];
        let signed = SignedOpen { kind: OwnerKind::Ed25519, signature: TextSignature::ed25519_text(&signature) };
        let open = BunkerOpen { create_key: CREATE_KEY, owner: Address([3; 32]), signed };

        open_instruction(&PAYER, &open).unwrap()
    }

    /// An unpaid execute of `vault` at `vault_index`, with the owner's signature in its args.
    fn execute(addresses: &BunkerAddresses) -> Instruction {
        let fixed =
            [addresses.bunker, addresses.vault, Address([6; 32]), BUNKER_PROGRAM, BUNKER_PROGRAM, Address([7; 32])];
        let signed = TextSignature::unsigned().execute_tail().unwrap();
        let data = [
            &instruction_discriminator("execute")[..],
            &[addresses.vault_index, 0],
            &[1, 0, 0, 0, 9],
            &[0; 8],
            &[0],
            &[0; 32],
            &signed,
        ];

        Instruction {
            program: BUNKER_PROGRAM,
            accounts: fixed.map(|address| AccountMeta { address, role: AccountRole::Writable }).to_vec(),
            data: data.concat(),
        }
    }

    fn relayed(instructions: Vec<Instruction>) -> Result<RelayedCall, String> {
        RelayedCall::parse(&Transaction {
            fee_payer: PAYER,
            instructions,
            budget: sdp_intents_planner::Budget {
                compute_unit_limit: 0,
                loaded_accounts_data_size_limit: 0,
                heap_size: 0,
            },
            priority_fee_lamports: 0,
        })
    }

    /// The open names its create key, and the execute after it must run the default vault of the
    /// bunker that the create key derives.
    #[test]
    fn an_open_belongs_to_the_bunker_of_its_create_key() {
        let opened = BunkerAddresses::opened_by(&CREATE_KEY).unwrap();
        let call = relayed(vec![open(), execute(&opened)]).unwrap();

        assert_eq!(call.open.map(|open| open.create_key), Some(CREATE_KEY));
        assert_eq!((call.bunker, call.vault, call.vault_index), (opened.bunker, opened.vault, 0));
        assert_eq!(call.unsigned_len, 8 + 2 + 5 + 8 + 1 + 32);

        let other = BunkerAddresses::of(opened.bunker, 1).unwrap();
        assert!(relayed(vec![open(), execute(&other)]).is_err());
        assert_eq!(relayed(vec![execute(&other)]).map(|call| call.vault_index), Ok(1));
    }

    /// An execute whose vault is not the vault of its index for its bunker is refused.
    #[test]
    fn an_execute_names_the_vault_of_its_index() {
        let mut wrong = execute(&BunkerAddresses::opened_by(&CREATE_KEY).unwrap());
        wrong.data[8] = 2;

        assert!(relayed(vec![wrong]).is_err());
    }
}
