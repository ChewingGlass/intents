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

use sdp_intents_planner::{ProviderSignature, Transaction};

use crate::message::{MessageVersion, WireMessage};
use crate::relay::{runs_only_approved_text, ApprovedText, Relay};
use crate::{Client, ClientError};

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
        tables: &[sdp_intents_spec::Address],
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

/// The signatures of `keys` over a relayed transaction, such as a bunker's launch with its new mint.
/// The caller generated each key for this request, and passes no other key: a service's list of
/// signers never chooses what it signs. A key signs only a relay of [`Relay::parse`]'s shape that
/// carries the owner's approved text, never as the fee payer, and only when the message needs its
/// signature.
pub fn sign_new_accounts(
    message: &WireMessage,
    keys: &[&Keypair],
    approved: &ApprovedText,
) -> Result<Vec<ProviderSignature>, ClientError> {
    let transaction = message.decode(&[])?;
    let relay =
        Relay::parse(&transaction)?.ok_or_else(|| ClientError::Relay("the transaction is no relay".to_owned()))?;
    runs_only_approved_text(message, &transaction, approved)?;

    keys.iter()
        .map(|key| {
            let address = sdp_intents_spec::Address(key.pubkey().to_bytes());

            if !relay.co_signers().contains(&address) {
                return Err(ClientError::Relay(format!(
                    "the relay does not need the new key {}",
                    crate::rpc::base58(address)
                )));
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
    use sdp_intents_planner::{Budget, Instruction};
    use sdp_intents_spec::Address;
    use solana_hash::Hash;

    use crate::bunker::OwnerSignatureBuf;
    use crate::message::read_transaction;

    use super::*;

    const PROGRAM: Address = Address([9; 32]);

    fn address(keypair: &Keypair) -> Address {
        Address(keypair.pubkey().to_bytes())
    }

    const APPROVED: [u8; 64] = [4; 64];

    /// The execute of the default vault of `create_key`'s bunker with the approved signature, which
    /// `fee_payer` and `mint` sign, as an instruction of `program`.
    fn execute(program: Address, create_key: &Address, fee_payer: &Keypair, mint: &Keypair) -> Instruction {
        let bunker = crate::bunker::BunkerAddresses::opened_by(create_key).unwrap();
        let meta = |address: Address, role| sdp_intents_planner::AccountMeta { address, role };
        let readonly = |address: Address| meta(address, sdp_intents_spec::AccountRole::Readonly);
        let accounts = vec![
            meta(bunker.bunker(), sdp_intents_spec::AccountRole::Writable),
            meta(bunker.vault(), sdp_intents_spec::AccountRole::Writable),
            readonly(Address([6; 32])),
            readonly(crate::bunker::BUNKER_PROGRAM),
            readonly(crate::bunker::BUNKER_PROGRAM),
            readonly(Address([7; 32])),
            meta(address(fee_payer), sdp_intents_spec::AccountRole::WritableSigner),
            meta(address(mint), sdp_intents_spec::AccountRole::WritableSigner),
        ];
        let discriminator = sdp_intents_registry_client::instruction_discriminator("execute");
        let (vault_index, no_fee) = ([0], [0]);
        let (invocation, start, lane, nonce, envelope) = ([1, 0, 0, 0, 1], [0; 8], [0], [0; 32], [0; 4]);
        let (in_args, kind, length) = ([0], [0], [64, 0, 0, 0]);
        let data = [
            &discriminator[..],
            &vault_index,
            &no_fee,
            &invocation,
            &start,
            &lane,
            &nonce,
            &envelope,
            &in_args,
            &kind,
            &length,
            &APPROVED,
        ]
        .concat();

        Instruction { program, accounts, data }
    }

    fn message(fee_payer: &Keypair, instructions: Vec<Instruction>) -> WireMessage {
        let transaction = Transaction {
            fee_payer: address(fee_payer),
            instructions,
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        };

        WireMessage::compile(&transaction, Hash::default(), MessageVersion::V1, &[]).unwrap()
    }

    fn launch(program: Address, create_key: &Address, fee_payer: &Keypair, mint: &Keypair) -> WireMessage {
        message(fee_payer, vec![execute(program, create_key, fee_payer, mint)])
    }

    /// The new mint signs the launch from the approved vault. A transaction of another program,
    /// another vault's execute, a key that the transaction does not need, and the fee payer's key are
    /// refused.
    #[test]
    fn a_new_key_signs_only_the_owners_relay_that_needs_it() {
        let (fee_payer, mint, other) = (Keypair::new(), Keypair::new(), Keypair::new());
        let owner = Address([3; 32]);
        let vault = crate::bunker::BunkerAddresses::opened_by(&owner).unwrap().vault();
        let approved = ApprovedText { owner, vault, signature: OwnerSignatureBuf::new(0, APPROVED.to_vec()) };
        let relayed = launch(crate::bunker::BUNKER_PROGRAM, &owner, &fee_payer, &mint);

        let signed = sign_new_accounts(&relayed, &[&mint], &approved).unwrap();
        let expected =
            ProviderSignature { signer: address(&mint), signature: mint.sign_message(relayed.bytes()).into() };
        assert_eq!(signed, [expected]);

        let another_owner = launch(crate::bunker::BUNKER_PROGRAM, &Address([5; 32]), &fee_payer, &mint);
        assert!(sign_new_accounts(&another_owner, &[&mint], &approved).is_err());
        let both =
            [owner, Address([5; 32])].map(|owner| execute(crate::bunker::BUNKER_PROGRAM, &owner, &fee_payer, &mint));
        assert!(sign_new_accounts(&message(&fee_payer, both.to_vec()), &[&mint], &approved).is_err());
        assert!(sign_new_accounts(&launch(PROGRAM, &owner, &fee_payer, &mint), &[&mint], &approved).is_err());
        assert!(sign_new_accounts(&relayed, &[&other], &approved).is_err());
        assert!(sign_new_accounts(&relayed, &[&fee_payer], &approved).is_err());
        let unapproved = ApprovedText { signature: OwnerSignatureBuf::new(0, vec![5; 64]), ..approved };
        assert!(sign_new_accounts(&relayed, &[&mint], &unapproved).is_err());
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
