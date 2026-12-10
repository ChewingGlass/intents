//! The two-transaction form of a bunker's execute. An ML-DSA-44 signature is 2,420 bytes, so a
//! large execute and its signature do not fit one 4,096-byte v1 transaction. The first transaction
//! then writes the signature to the fee payer's buffer for the bunker, and the execute reads it from
//! there and closes the buffer to the fee payer (`programs/bunker/src/signature_source.rs`).
//!
//! The choice comes from the serialized size of the one-transaction form, so a call that fits never
//! pays for a second transaction.

use sdp_intents_bunker_text::SIGNATURE_BUFFER_SEED;
use sdp_intents_message::{MessageVersion, WireMessage};
use sdp_intents_planner::{AccountMeta, Budget, Instruction, Transaction};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::{AccountRole, Address};

use super::compact::{length_prefixed, SIGNATURE_IN_BUFFER};
use super::execute_accounts::{BUNKER, SIGNATURE_BUFFER};
use super::{
    is_execute, meta, signed_transaction, vec_bytes, BunkerCall, OwnerKind, OwnerSignature, TextSignature,
    BUNKER_PROGRAM, SYSTEM_PROGRAM,
};

/// The write creates one account and copies the signature into it.
const WRITE_UNITS: u32 = 30_000;
/// The bunker program holds about 0.8 MB, which counts toward the loaded data.
const WRITE_LOADED_DATA: u32 = 2 * 1024 * 1024;

/// How an execute carries the owner's signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignaturePlacement {
    /// In the execute's data, in one transaction.
    Args,
    /// In the fee payer's signature buffer, which a transaction before the execute writes.
    Buffer,
}

/// The transactions that run a signed call, in the order that they land.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedTransactions {
    /// The write of the owner's signature to its buffer, when the execute reads it from there.
    pub signature_buffer: Option<Transaction>,
    pub execute: Transaction,
}

/// The fee payer's signature buffer for `bunker`, which the bunker owns.
pub fn signature_buffer_address(bunker: &Address, writer: &Address) -> Result<Address, String> {
    let program = solana_address::Address::new_from_array(BUNKER_PROGRAM.0);

    solana_address::Address::try_find_program_address(&[SIGNATURE_BUFFER_SEED, &bunker.0, &writer.0], &program)
        .map(|(address, _)| Address(address.to_bytes()))
        .ok_or_else(|| "the signature buffer has no program address".to_owned())
}

/// The account in the place of the signature buffer, for an execute that carries its signature.
pub(crate) fn no_signature_buffer() -> AccountMeta {
    meta(BUNKER_PROGRAM, AccountRole::Readonly)
}

/// Where the call's execute carries a signature of `kind`, from the size of the one-transaction
/// form with a signature of that length. The fee payer's fee depends on it, so the service decides
/// before the owner signs.
pub fn signature_placement(
    call: &BunkerCall,
    kind: OwnerKind,
    fee_payer: &Address,
) -> Result<SignaturePlacement, String> {
    unsigned_signature_placement(&signed_transaction(call, &TextSignature::unsigned(), fee_payer)?, kind)
}

/// [`signature_placement`] of the unsigned transaction that the owner reviews. The wallet prices the
/// relay from it, so the wallet and the service measure the same bytes.
pub fn unsigned_signature_placement(unsigned: &Transaction, kind: OwnerKind) -> Result<SignaturePlacement, String> {
    let placeholder = vec![0; kind.signature_len()];
    let signed_tail = TextSignature::of_text(OwnerSignature::new(kind.get(), &placeholder)).execute_tail()?;
    let unsigned_tail = TextSignature::unsigned().execute_tail()?;

    let mut inline = unsigned.clone();
    let execute = inline.instructions.last_mut().ok_or("the bunker call contains no instruction")?;
    if !is_execute(execute) || !execute.data.ends_with(&unsigned_tail) {
        return Err("the transaction does not end with an unsigned execute".to_owned());
    }

    let call_len = execute.data.len().checked_sub(unsigned_tail.len()).ok_or("the execute is shorter than its tail")?;
    execute.data.truncate(call_len);
    execute.data.extend_from_slice(&signed_tail);

    match fits_one_transaction(&inline)? {
        true => Ok(SignaturePlacement::Args),
        false => Ok(SignaturePlacement::Buffer),
    }
}

/// The call's execute with the owner's signature in its data when that fits one transaction, and
/// else [`buffered_transactions`].
pub fn signed_transactions(
    call: &BunkerCall,
    owner: &TextSignature<'_>,
    fee_payer: &Address,
) -> Result<SignedTransactions, String> {
    let inline = signed_transaction(call, owner, fee_payer)?;

    match fits_one_transaction(&inline)? {
        true => Ok(SignedTransactions { signature_buffer: None, execute: inline }),
        false => buffered_transactions(call, owner, fee_payer),
    }
}

/// The write of the owner's signature to the fee payer's buffer, and the execute that reads it.
pub fn buffered_transactions(
    call: &BunkerCall,
    owner: &TextSignature<'_>,
    fee_payer: &Address,
) -> Result<SignedTransactions, String> {
    let execute = buffered_execute(signed_transaction(call, owner, fee_payer)?, owner)?;
    if !fits_one_transaction(&execute)? {
        return Err("the execute does not fit one transaction, even with its signature in a buffer".to_owned());
    }

    let bunker = executed_bunker(&execute)?;

    Ok(SignedTransactions {
        signature_buffer: Some(signature_buffer_transaction(fee_payer, &bunker, owner.signature)?),
        execute,
    })
}

/// The one transaction that writes `signature` to `writer`'s buffer for `bunker`.
pub fn signature_buffer_transaction(
    writer: &Address,
    bunker: &Address,
    signature: OwnerSignature<'_>,
) -> Result<Transaction, String> {
    Ok(Transaction {
        fee_payer: *writer,
        instructions: vec![write_signature_buffer(writer, bunker, signature)?],
        budget: Budget {
            compute_unit_limit: WRITE_UNITS,
            loaded_accounts_data_size_limit: WRITE_LOADED_DATA,
            heap_size: 32 * 1024,
        },
        priority_fee_lamports: 0,
    })
}

/// The bunker's `write_signature_buffer`: the writer pays the buffer's rent, and the execute that
/// reads the buffer returns it.
pub fn write_signature_buffer(
    writer: &Address,
    bunker: &Address,
    signature: OwnerSignature<'_>,
) -> Result<Instruction, String> {
    Ok(Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![
            meta(*writer, AccountRole::WritableSigner),
            meta(*bunker, AccountRole::Readonly),
            meta(signature_buffer_address(bunker, writer)?, AccountRole::Writable),
            meta(SYSTEM_PROGRAM, AccountRole::Readonly),
        ],
        data: [
            &instruction_discriminator("write_signature_buffer")[..],
            &[signature.kind()],
            &vec_bytes(signature.bytes())?,
        ]
        .concat(),
    })
}

/// The signature that a `write_signature_buffer` instruction's data writes.
pub fn written_signature(data: &[u8]) -> Result<OwnerSignature<'_>, String> {
    let args = data
        .strip_prefix(&instruction_discriminator("write_signature_buffer")[..])
        .ok_or("the instruction is no signature buffer write")?;
    let ([kind], rest) = args.split_first_chunk::<1>().ok_or("the buffer write has no owner kind")?;

    match length_prefixed(rest) {
        Some((signature, [])) => Ok(OwnerSignature::new(*kind, signature)),
        _ => Err("the buffer write's signature does not end its data".to_owned()),
    }
}

/// The bunker's `close_signature_buffer`, which returns the rent of a buffer that no execute read.
pub fn close_signature_buffer(writer: &Address, bunker: &Address) -> Result<Instruction, String> {
    Ok(Instruction {
        program: BUNKER_PROGRAM,
        accounts: vec![
            meta(*writer, AccountRole::WritableSigner),
            meta(*bunker, AccountRole::Readonly),
            meta(signature_buffer_address(bunker, writer)?, AccountRole::Writable),
        ],
        data: instruction_discriminator("close_signature_buffer").to_vec(),
    })
}

/// `inline` with the owner's signature read from the fee payer's buffer: the data ends with the
/// buffer's variant in place of the signature, and the execute names the buffer.
fn buffered_execute(mut inline: Transaction, owner: &TextSignature<'_>) -> Result<Transaction, String> {
    let fee_payer = inline.fee_payer;
    let execute = inline.instructions.last_mut().ok_or("the bunker call contains no instruction")?;
    if !is_execute(execute) {
        return Err("only an execute reads the owner's signature from a buffer".to_owned());
    }

    let bunker = execute.accounts.get(BUNKER).map(|meta| meta.address).ok_or("the execute names no bunker")?;
    let signed_len = owner.execute_tail()?.len();
    let unsigned_len = execute.data.len().checked_sub(signed_len).ok_or("the execute is shorter than its signature")?;

    execute.data.truncate(unsigned_len);
    execute.data.extend_from_slice(&[&vec_bytes(owner.form.wire())?[..], &[SIGNATURE_IN_BUFFER]].concat());
    let buffer = execute.accounts.get_mut(SIGNATURE_BUFFER).ok_or("the execute has no signature buffer account")?;
    *buffer = meta(signature_buffer_address(&bunker, &fee_payer)?, AccountRole::Writable);

    Ok(inline)
}

fn executed_bunker(execute: &Transaction) -> Result<Address, String> {
    execute
        .instructions
        .last()
        .and_then(|instruction| instruction.accounts.get(BUNKER))
        .map(|meta| meta.address)
        .ok_or_else(|| "the execute names no bunker".to_owned())
}

/// Whether the signed v1 transaction fits its 4,096-byte limit.
fn fits_one_transaction(transaction: &Transaction) -> Result<bool, String> {
    let message = WireMessage::compile(transaction, Default::default(), MessageVersion::V1, &[])
        .map_err(|error| error.to_string())?;

    Ok(message.check_size().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bunker::compact::{SignatureSource, SIGNATURE_IN_ARGS};

    const BUNKER: Address = Address([7; 32]);
    const WRITER: Address = Address([8; 32]);

    #[test]
    fn the_buffer_is_the_bunker_pda_of_the_seed_the_bunker_and_the_writer() {
        let program = solana_address::Address::new_from_array(BUNKER_PROGRAM.0);
        let seeds: [&[u8]; 3] = [b"signature-buffer", &[7; 32], &[8; 32]];
        let (expected, _) = solana_address::Address::find_program_address(&seeds, &program);

        assert_eq!(signature_buffer_address(&BUNKER, &WRITER), Ok(Address(expected.to_bytes())));
    }

    /// The first 8 bytes of the SHA-256 of `global:` and the instruction's name, as Anchor names them.
    #[test]
    fn the_buffer_instructions_keep_their_discriminators() {
        assert_eq!(instruction_discriminator("write_signature_buffer"), [126, 29, 229, 7, 68, 225, 5, 235]);
        assert_eq!(instruction_discriminator("close_signature_buffer"), [145, 81, 131, 74, 109, 130, 28, 206]);
    }

    #[test]
    fn a_write_reads_back_its_signature() {
        let signature = OwnerSignature::new(OwnerKind::MlDsa44.get(), &[9; 2_420]);
        let write = write_signature_buffer(&WRITER, &BUNKER, signature).unwrap();

        assert_eq!(written_signature(&write.data), Ok(signature));
        assert!(written_signature(&write.data[..write.data.len().saturating_sub(1)]).is_err());
        assert!(written_signature(&[&write.data[..], &[0]].concat()).is_err());
        assert!(written_signature(&close_signature_buffer(&WRITER, &BUNKER).unwrap().data).is_err());
    }

    fn unsigned_execute(call_len: usize) -> Transaction {
        let data = [
            &instruction_discriminator("execute")[..],
            &vec![1; call_len],
            &TextSignature::unsigned().execute_tail().unwrap(),
        ]
        .concat();

        Transaction {
            fee_payer: WRITER,
            instructions: vec![Instruction {
                program: BUNKER_PROGRAM,
                accounts: vec![meta(BUNKER, AccountRole::Writable)],
                data,
            }],
            budget: Budget {
                compute_unit_limit: WRITE_UNITS,
                loaded_accounts_data_size_limit: WRITE_LOADED_DATA,
                heap_size: 32 * 1024,
            },
            priority_fee_lamports: 0,
        }
    }

    /// The wallet prices the relay from the unsigned execute, so a large execute of an ML-DSA-44 owner
    /// counts the buffer write, as the service's quote does.
    #[test]
    fn the_unsigned_execute_places_the_signature_by_the_owners_kind() {
        let small = unsigned_execute(100);
        let large = unsigned_execute(2_000);

        assert_eq!(unsigned_signature_placement(&small, OwnerKind::Ed25519), Ok(SignaturePlacement::Args));
        assert_eq!(unsigned_signature_placement(&small, OwnerKind::MlDsa44), Ok(SignaturePlacement::Args));
        assert_eq!(unsigned_signature_placement(&large, OwnerKind::Ed25519), Ok(SignaturePlacement::Args));
        assert_eq!(unsigned_signature_placement(&large, OwnerKind::MlDsa44), Ok(SignaturePlacement::Buffer));
    }

    #[test]
    fn a_signed_or_foreign_transaction_has_no_unsigned_placement() {
        let mut signed = unsigned_execute(100);
        if let Some(execute) = signed.instructions.last_mut() {
            execute.data.push(0);
        }
        let mut foreign = unsigned_execute(100);
        if let Some(execute) = foreign.instructions.last_mut() {
            execute.program = SYSTEM_PROGRAM;
        }

        assert!(unsigned_signature_placement(&signed, OwnerKind::Ed25519).is_err());
        assert!(unsigned_signature_placement(&foreign, OwnerKind::Ed25519).is_err());
    }

    #[test]
    fn an_execute_names_the_source_of_its_signature() {
        let signature = OwnerSignature::new(0, &[5; 64]);
        let in_args = [&[SIGNATURE_IN_ARGS, 0][..], &vec_bytes(&[5; 64]).unwrap()].concat();

        assert_eq!(SignatureSource::parse(&in_args), Ok(SignatureSource::Args(signature)));
        assert_eq!(SignatureSource::parse(&[SIGNATURE_IN_BUFFER]), Ok(SignatureSource::Buffer));
        assert!(SignatureSource::parse(&[SIGNATURE_IN_BUFFER, 0]).is_err());
        assert!(SignatureSource::parse(&[2]).is_err());
        assert!(SignatureSource::parse(&in_args[..in_args.len().saturating_sub(1)]).is_err());
    }
}
