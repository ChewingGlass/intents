//! The Vector instructions of a text transaction: the verifier's `Verify` and Vector's `Advance` and
//! `Passthrough`, in the encodings that the two programs read.

use solana_address::Address as SolanaAddress;

use intents_engine::payers::{SYSTEM_PROGRAM, TRANSFER};
use intents_planner::{AccountMeta, Instruction};
use intents_spec::wire::{PodU16, Zero2, Zero4};
use intents_spec::{AccountRole, Address};
use intents_vector_text::args::VerifyRequestV3;
use intents_vector_text::passthrough::MAX_INNER_ACCOUNTS;
use intents_vector_text::vector::{ADVANCE, PASSTHROUGH};

use super::CallError;

pub(crate) const SYSVAR: Address =
    Address(SolanaAddress::from_str_const("Sysvar1nstructions1111111111111111111111111").to_bytes());

/// The bytes after the tag of `Verify`, up to the owner's signature, with an empty envelope. `Verify`
/// holds no text: the registry check returns it to the verifier.
pub(crate) enum VerifyRequest<'a> {
    Execute,
    Direct { direct: &'a [u8] },
    Cancel,
    RelayedCancel,
}

impl VerifyRequest<'_> {
    pub(crate) fn data(&self) -> Result<Vec<u8>, CallError> {
        let envelope_len = PodU16::new(0);
        let (head, direct) = match *self {
            Self::Execute => (VerifyRequestV3::Execute { envelope_len, zero: Zero4::default() }, &[][..]),
            Self::Direct { direct } => {
                let direct_len = u16::try_from(direct.len()).map_err(|_| "the direct arguments are too long")?;
                let head = VerifyRequestV3::Direct {
                    envelope_len,
                    direct_len: PodU16::new(direct_len),
                    zero: Zero2::default(),
                };

                (head, direct)
            }
            Self::Cancel => (VerifyRequestV3::Cancel { envelope_len, zero: Zero4::default() }, &[][..]),
            Self::RelayedCancel => (VerifyRequestV3::RelayedCancel { envelope_len, zero: Zero4::default() }, &[][..]),
        };

        Ok([&[0][..], bytemuck::bytes_of(&head), direct].concat())
    }
}

/// Moves the main nonce, or the nonce of `lane`.
pub(crate) fn advance(core: Address, vector: Address, lane: Option<Address>) -> Instruction {
    Instruction {
        program: core,
        accounts: [writable(vector)].into_iter().chain(lane.map(writable)).chain([read(SYSVAR)]).collect(),
        data: [&[ADVANCE][..], &u64::MAX.to_le_bytes()].concat(),
    }
}

/// Runs `calls` as `authority`, which is the Vector account or its system wallet. Vector signs for
/// the authority by seeds, so its signer flag leaves the transaction.
pub(crate) fn passthrough(
    core: Address,
    vector: Address,
    authority: Address,
    calls: &[Instruction],
) -> Result<Instruction, CallError> {
    let count = u8::try_from(calls.len()).map_err(|_| "a Passthrough holds too many calls")?;
    let encoded = calls
        .iter()
        .map(|call| {
            let accounts = u8::try_from(call.accounts.len()).ok().filter(|count| *count <= MAX_INNER_ACCOUNTS);
            let accounts = accounts.ok_or("a Vector inner call can take up to 64 accounts")?;
            let len = u16::try_from(call.data.len()).map_err(|_| "a Vector inner call holds too much data")?;

            Ok([&[accounts][..], &len.to_le_bytes(), &call.data].concat())
        })
        .collect::<Result<Vec<_>, CallError>>()?;
    let metas = calls.iter().flat_map(|call| {
        let accounts = call.accounts.iter().map(|meta| AccountMeta {
            role: AccountRole::new(meta.role.writable(), meta.role.signer() && meta.address != authority),
            ..*meta
        });

        core::iter::once(read(call.program)).chain(accounts)
    });

    Ok(Instruction {
        program: core,
        accounts: [read(SYSVAR), read(vector)].into_iter().chain(metas).collect(),
        data: [&[PASSTHROUGH, 1, u8::from(vector != authority), count][..], &encoded.concat()].concat(),
    })
}

/// A System transfer of `lamports` from `from`, which signs, to `to`.
pub(crate) fn transfer(from: Address, to: AccountMeta, lamports: u64) -> Instruction {
    Instruction {
        program: SYSTEM_PROGRAM,
        accounts: vec![AccountMeta { address: from, role: AccountRole::WritableSigner }, to],
        data: [&TRANSFER[..], &lamports.to_le_bytes()].concat(),
    }
}

pub(crate) fn read(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Readonly }
}

pub(crate) fn writable(address: Address) -> AccountMeta {
    AccountMeta { address, role: AccountRole::Writable }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `args.rs` in `vector-text` pins the same offsets: the head at 1..8 and the direct arguments
    /// after the empty envelope.
    #[test]
    fn a_request_writes_its_head_then_its_direct_arguments() {
        let direct = VerifyRequest::Direct { direct: &[7] }.data().unwrap();
        assert_eq!(direct, [0, 2, 0, 0, 1, 0, 0, 0, 7]);

        let cancel = VerifyRequest::Cancel.data().unwrap();
        assert_eq!(cancel, [0, 3, 0, 0, 0, 0, 0, 0]);
    }
}
