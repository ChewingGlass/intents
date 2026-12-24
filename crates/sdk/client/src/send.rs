//! Signs and sends transactions. A signer signs the serialized message, of any version.

use std::time::Duration;

use solana_commitment_config::CommitmentConfig;
use solana_keypair::Keypair;
use solana_rpc_client::rpc_client::SerializableMessage;
use solana_rpc_client_api::client_error::Error as RpcClientError;
use solana_rpc_client_api::config::RpcSendTransactionConfig;
use solana_rpc_client_api::request::RpcError;
use solana_signature::Signature;
use solana_signer::Signer as _;
use solana_transaction::versioned::VersionedTransaction;

use intents_planner::{ProviderSignature, Transaction};

use crate::message::{MessageVersion, WireMessage};
use crate::relay::{runs_only_approved_text, ApprovedText};
use crate::{Client, ClientError};
use intents_check_call::vector::HeldSignature;

/// The wait before the first status read. Each later read waits twice as long, up to
/// [`MAX_STATUS_WAIT`]. A surfnet lands a transaction in one short slot.
const FIRST_STATUS_WAIT: Duration = Duration::from_millis(20);
/// The longest wait between two status reads. The RPC client's `send_and_confirm_transaction`
/// waits this long before every read.
const MAX_STATUS_WAIT: Duration = Duration::from_millis(500);

struct ExactMessage<'a>(&'a WireMessage);

impl SerializableMessage for ExactMessage<'_> {
    fn serialize(&self) -> Vec<u8> {
        self.0.bytes().to_vec()
    }
}

impl Client {
    /// Quotes the exact message that the payer signs.
    pub fn fee_for_message(&self, message: &WireMessage) -> Result<u64, ClientError> {
        Ok(self.rpc.get_fee_for_message(&ExactMessage(message))?)
    }

    /// Compiles `transaction` as v1 with a recent blockhash, signs it, and sends it.
    pub fn send(&self, transaction: &Transaction, signers: &[&Keypair]) -> Result<Signature, ClientError> {
        let message = WireMessage::compile(transaction, self.recent_blockhash()?, MessageVersion::V1, &[])?;

        self.send_and_confirm(&sign(&message, signers, &[])?)
    }

    /// Signs a serialized message, such as the one that `prepare` returns, and sends it. Each
    /// signer that the message requires must be in `signers` or in `presigned`.
    pub fn send_presigned(
        &self,
        message: &[u8],
        signers: &[&Keypair],
        presigned: &[ProviderSignature],
    ) -> Result<Signature, ClientError> {
        self.send_and_confirm(&sign_message(message, signers, presigned)?)
    }

    /// [`Client::send_presigned`] with no provider signatures.
    pub fn send_message(&self, message: &[u8], signers: &[&Keypair]) -> Result<Signature, ClientError> {
        self.send_and_confirm(&sign_message(message, signers, &[])?)
    }

    /// Sends `transaction` with a preflight at the client's commitment, then reads its status until
    /// it lands at that commitment, fails, or its blockhash expires. The blockhash is read only at
    /// the longest wait, so a transaction that lands soon costs no blockhash read.
    fn send_and_confirm(&self, transaction: &VersionedTransaction) -> Result<Signature, ClientError> {
        let commitment = self.rpc.commitment();
        let config = RpcSendTransactionConfig {
            preflight_commitment: Some(commitment.commitment),
            ..RpcSendTransactionConfig::default()
        };
        let signature = self.rpc.send_transaction_with_config(transaction, config)?;
        let blockhash = transaction.message.recent_blockhash();
        let mut wait = FIRST_STATUS_WAIT;

        loop {
            std::thread::sleep(wait);

            match self.rpc.get_signature_status_with_commitment(&signature, commitment)? {
                Some(Ok(())) => return Ok(signature),
                Some(Err(error)) => return Err(RpcClientError::from(error).into()),
                None if wait < MAX_STATUS_WAIT => wait = wait.saturating_mul(2).min(MAX_STATUS_WAIT),
                None if self.rpc.is_blockhash_valid(blockhash, CommitmentConfig::processed())? => {}
                None => {
                    let expired = format!("the blockhash of {signature} expired before it landed");

                    return Err(RpcClientError::from(RpcError::ForUser(expired)).into());
                }
            }
        }
    }

    pub fn recent_blockhash(&self) -> Result<solana_hash::Hash, ClientError> {
        Ok(self.rpc.get_latest_blockhash_with_commitment(CommitmentConfig::confirmed())?.0)
    }

    /// The message of `transaction` at a recent blockhash, of `version`, with the lookup tables at
    /// `tables` read over RPC.
    pub fn compile(
        &self,
        transaction: &Transaction,
        version: MessageVersion,
        tables: &[intents_spec::Address],
    ) -> Result<WireMessage, ClientError> {
        let tables = self.lookup_tables(tables)?;
        let message = WireMessage::compile(transaction, self.recent_blockhash()?, version, &tables)?;
        message.check_size()?;

        Ok(message)
    }
}

/// The transaction of a serialized message, signed by each signer that it requires. A provider's
/// signature in `presigned` stands for a signer that no keypair of `signers` holds.
pub fn sign_message(
    message: &[u8],
    signers: &[&Keypair],
    presigned: &[ProviderSignature],
) -> Result<VersionedTransaction, ClientError> {
    sign(&WireMessage::parse(message)?, signers, presigned)
}

/// The signatures of `keys` over a Vector transaction that creates their accounts, such as a launch
/// with its new mint. The caller generated each key for this request and passes no other key: a
/// service's list of signers never chooses what it signs. A key signs only the transaction of the
/// owner's approved text, never as the fee payer, and only when the message needs its signature.
/// `held` is where the `Verify` reads the owner's signature, as `HeldSignature::locate` finds it from
/// the wallet and the chain.
pub fn sign_new_accounts(
    message: &WireMessage,
    keys: &[&Keypair],
    approved: &ApprovedText,
    held: &HeldSignature,
) -> Result<Vec<ProviderSignature>, ClientError> {
    let transaction = message.decode(&[])?;
    runs_only_approved_text(message, &transaction, approved, held)?;
    let co_signers: Vec<_> = message.signers().into_iter().filter(|signer| *signer != transaction.fee_payer).collect();

    keys.iter()
        .map(|key| {
            let address = intents_spec::Address(key.pubkey().to_bytes());
            if !co_signers.contains(&address) {
                let address = crate::rpc::base58(address);
                return Err(ClientError::Relay(format!("the transaction does not need the new key {address}")));
            }

            Ok(ProviderSignature { signer: address, signature: key.sign_message(message.bytes()).into() })
        })
        .collect()
}

pub fn sign(
    message: &WireMessage,
    signers: &[&Keypair],
    presigned: &[ProviderSignature],
) -> Result<VersionedTransaction, ClientError> {
    let signatures = message
        .signers()
        .iter()
        .map(|key| {
            let signer = signers.iter().find(|signer| signer.pubkey().to_bytes() == key.0);
            let provider = presigned.iter().find(|signed| signed.signer == *key);

            signer
                .map(|signer| signer.sign_message(message.bytes()))
                .or_else(|| provider.map(|signed| Signature::from(signed.signature)))
                .ok_or_else(|| ClientError::MissingSigner(crate::rpc::base58(*key)))
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(VersionedTransaction { signatures, message: message.solana().clone() })
}

#[cfg(test)]
mod tests {
    use intents_planner::{Budget, Instruction};
    use intents_spec::Address;
    use solana_hash::Hash;

    use crate::message::read_transaction;

    use super::*;

    const PROGRAM: Address = Address([9; 32]);
    const SIGNATURE: [u8; 64] = [4; 64];
    const VECTOR: Address = Address([2; 32]);

    /// Where the `Verify` of an Ed25519 owner's `transaction` holds the signature.
    fn held(transaction: &WireMessage) -> HeldSignature {
        use intents_vector_text::identity::{VectorIdentityTail, VectorScope};
        let wallet = intents_check_call::vector::VectorWallet {
            addresses: intents_check_call::vector::VectorAddresses { vector: VECTOR, system: Address([5; 32]) },
            verifier: PROGRAM,
            scheme: intents_check_call::vector::Scheme::Ed25519,
            key: &[8; 32],
            tail: VectorIdentityTail { scope: VectorScope::Own, index: 0 },
            nonce: [3; 32],
        };

        HeldSignature::locate(&wallet, &transaction.decode(&[]).unwrap(), None).unwrap()
    }

    fn address(keypair: &Keypair) -> Address {
        Address(keypair.pubkey().to_bytes())
    }

    /// A Vector-shaped transaction: a Verify with an empty envelope and `signature` after its data,
    /// whose message account is `message`, then a passthrough that `mint` signs.
    fn launch(fee_payer: &Keypair, mint: &Keypair, message: Address, signature: &[u8]) -> Transaction {
        let meta = |address, role| intents_planner::AccountMeta { address, role };
        let readonly = |address| meta(address, intents_spec::AccountRole::Readonly);
        let verify = Instruction {
            program: PROGRAM,
            accounts: vec![readonly(VECTOR), readonly(message)],
            data: [&[0; 11][..], &[3], signature].concat(),
        };
        let passthrough = Instruction {
            program: Address([8; 32]),
            accounts: vec![meta(address(mint), intents_spec::AccountRole::WritableSigner)],
            data: vec![1],
        };

        Transaction {
            fee_payer: address(fee_payer),
            instructions: vec![verify, passthrough],
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        }
    }

    fn compiled(transaction: &Transaction) -> WireMessage {
        WireMessage::compile(transaction, Hash::default(), MessageVersion::Legacy, &[]).unwrap()
    }

    /// The new mint signs the submitted launch of the approved text. Another instruction, another
    /// owner signature, a key that the message does not need, and the fee payer's key are refused.
    #[test]
    fn a_new_key_signs_only_the_approved_transaction_that_needs_it() {
        let (fee_payer, mint, other) = (Keypair::new(), Keypair::new(), Keypair::new());
        let placeholder = intents_check_call::vector::MESSAGE_PLACEHOLDER;
        let reviewed = compiled(&launch(&fee_payer, &mint, placeholder, &[]));
        let approved = ApprovedText::new(&reviewed, SIGNATURE.to_vec()).unwrap();
        let submitted = compiled(&launch(&fee_payer, &mint, Address([7; 32]), &SIGNATURE));
        let sign =
            |message: &WireMessage, keys: &[&Keypair]| sign_new_accounts(message, keys, &approved, &held(message));

        let signed = sign(&submitted, &[&mint]).unwrap();
        let expected =
            ProviderSignature { signer: address(&mint), signature: mint.sign_message(submitted.bytes()).into() };
        assert_eq!(signed, [expected]);

        let mut appended = launch(&fee_payer, &mint, Address([7; 32]), &SIGNATURE);
        appended.instructions.push(Instruction { program: Address([6; 32]), accounts: Vec::new(), data: vec![] });
        assert!(sign(&compiled(&appended), &[&mint]).is_err());
        let resigned = compiled(&launch(&fee_payer, &mint, Address([7; 32]), &[5; 64]));
        assert!(sign(&resigned, &[&mint]).is_err());
        assert!(sign(&submitted, &[&other]).is_err());
        assert!(sign(&submitted, &[&fee_payer]).is_err());
    }

    /// A legacy transaction writes its signatures before the message, and a v1 one after it.
    #[test]
    fn reads_a_signed_transaction_of_each_version() {
        let signer = Keypair::new();
        let original = Transaction {
            fee_payer: Address(signer.pubkey().to_bytes()),
            instructions: vec![Instruction { program: PROGRAM, accounts: Vec::new(), data: vec![1] }],
            budget: Budget { compute_unit_limit: 20_000, loaded_accounts_data_size_limit: 9_000, heap_size: 64 * 1024 },
            priority_fee_lamports: 0,
        };

        for version in [MessageVersion::Legacy, MessageVersion::V0, MessageVersion::V1] {
            let message = WireMessage::compile(&original, Hash::default(), version, &[]).unwrap();
            let signed = sign(&message, &[&signer], &[]).unwrap();
            let bytes = wincode::serialize(&signed).unwrap();
            let read = read_transaction(&bytes).unwrap();

            assert_eq!(read.message, message);
            assert_eq!(read.signatures, [<[u8; 64]>::from(signer.sign_message(message.bytes()))]);
            assert!(read_transaction(&[&bytes[..], &[0]].concat()).is_err());
        }
    }
}
