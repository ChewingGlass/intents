use intents_check_call::vector::signature_buffer;
use intents_planner::{AccountMeta, Instruction};
use intents_spec::{AccountRole, Address};

use crate::ServiceError;

use super::refused;

const OPEN: u8 = 0x85;
const WRITE: u8 = 0x86;
const CLOSE: u8 = 0x87;
/// One write fits a v1 message with its siblings, and the buffer takes any part of its length.
const WRITE_LEN: usize = 800;

/// The account that holds a signature too long for the Verify instruction. Its writer, the fee
/// payer, opens it, writes the signature in parts and closes it for the rent.
pub(super) struct SignatureBuffer {
    verifier: Address,
    writer: Address,
    pub address: Address,
}

impl SignatureBuffer {
    pub(super) fn new(verifier: Address, writer: Address) -> Result<Self, ServiceError> {
        Ok(Self { verifier, writer, address: signature_buffer(&verifier, &writer).map_err(refused)? })
    }

    pub(super) fn open(&self) -> Instruction {
        let mut open = self.call(vec![OPEN]);
        open.accounts.push(AccountMeta { address: Address::default(), role: AccountRole::Readonly });

        open
    }

    pub(super) fn write(&self, signature: &[u8]) -> Result<Vec<Instruction>, ServiceError> {
        signature
            .chunks(WRITE_LEN)
            .enumerate()
            .map(|(index, part)| {
                let offset =
                    u16::try_from(index.saturating_mul(WRITE_LEN)).map_err(|error| refused(error.to_string()))?;

                let len = u32::try_from(part.len()).map_err(|error| refused(error.to_string()))?;

                Ok(self.call([&[WRITE][..], &offset.to_le_bytes(), &len.to_le_bytes(), part].concat()))
            })
            .collect()
    }

    pub(super) fn close(&self) -> Instruction {
        self.call(vec![CLOSE])
    }

    fn call(&self, data: Vec<u8>) -> Instruction {
        Instruction {
            program: self.verifier,
            accounts: vec![
                AccountMeta { address: self.writer, role: AccountRole::WritableSigner },
                AccountMeta { address: self.address, role: AccountRole::Writable },
            ],
            data,
        }
    }
}
