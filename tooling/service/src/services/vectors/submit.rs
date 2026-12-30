use base64::Engine as _;
use serde::{Deserialize, Serialize};

use intents_chain::{Freshness, RecentBlockhash};
use intents_check_call::relay_payer::RELAY_BUDGET;
use intents_check_call::vector::{bind_message, SignatureSlot, VectorPrograms, VectorWallet};
use intents_client::json::{base58, base64};
use intents_client::message::{LookupTable, MessageVersion, WireMessage};
use intents_planner::{Budget, Instruction, Transaction};
use intents_spec::Address;

use crate::planning::lookup_tables;
use crate::services::message_simulation::failed_run;
use crate::{Service, ServiceError};

use super::buffer::SignatureBuffer;
use super::cancel::{read_lane, wallet_and_lane};
use super::chain_reads::not_open;
use super::create::compile;
use super::refused;
use super::scheme::Scheme;
use super::state::Pending;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Submit {
    preview: String,
    signature: String,
    /// The base64 header of the off-chain message that the owner's wallet signed around the text.
    /// Without it, the owner signed the raw text.
    #[serde(default)]
    envelope: Option<String>,
}

/// What a submit answers. A relayed text with no new key and an inline signature lands at once. Any
/// other text answers `messageBytes`, which the fee payer signs and sends.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Submitted {
    Landed {
        signature: String,
    },
    Sign {
        #[serde(flatten)]
        message: SubmittedMessageBytes,
    },
    /// An ML-DSA-44 signature that does not fit inline goes in a buffer. The fill messages land
    /// before `messageBytes`, and the close message lands after it.
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(test, ts(optional_fields))]
    Buffered {
        #[serde(flatten)]
        message: SubmittedMessageBytes,
        signature_buffer_messages: Vec<String>,
        close_message_bytes: String,
        /// The writer of the buffer of a relayed text, which the relay request names again.
        #[serde(skip_serializing_if = "Option::is_none")]
        signature_writer: Option<String>,
    },
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubmittedMessageBytes {
    message_bytes: String,
    last_valid_block_height: u64,
    /// The keys of new accounts that sign beside the fee payer, after the page approves the message.
    co_signers: Vec<String>,
}

pub(crate) async fn submit(service: &Service, request: Submit) -> Result<Submitted, ServiceError> {
    let pending = service.vector_wallets.load(&request.preview)?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let scheme =
        Scheme::of_verifier(&programs, &pending.verifier).ok_or_else(|| refused("unsupported Vector verifier"))?;
    let decode =
        |text: &str| base64::engine::general_purpose::STANDARD.decode(text).map_err(|error| refused(error.to_string()));
    let signature = decode(&request.signature)?;
    let envelope = request.envelope.as_deref().map(decode).transpose()?.unwrap_or_default();
    let signed = pending.call.signed_text(envelope).map_err(refused)?;
    check_signature(scheme, &pending, signed.message(), &signature)?;

    let accounts = wallet_and_lane(service, pending.vector, pending.call.lane).await?;
    let [Some(account), lane_account @ ..] = accounts.as_slice() else {
        return Err(not_open());
    };
    let wallet = VectorWallet::read(programs, pending.vector, account.owner, &account.data).map_err(refused)?;
    let lane = read_lane(programs, pending.call.lane, lane_account, &pending.vector)?;
    if wallet.effective_nonce(lane.as_ref()) != pending.call.nonce
        || wallet.key != pending.call.key
        || wallet.verifier != pending.verifier
    {
        return Err(refused("the Vector wallet changed after this preview"));
    }

    let transaction =
        submitted_transaction(&signed.transaction(&signature).map_err(refused)?, pending.relay, &pending.preamble);
    let tables = lookup_tables(&service.chain, &pending.tables).await?;
    let recent = match pending.relay {
        true => service.chain.latest_finalized_blockhash().await?,
        false => service.chain.latest_blockhash().await?,
    };
    // A v1 message has no address lookup tables, so a direct submit with tables stays v0.
    let version = match tables.is_empty() {
        true => MessageVersion::V1,
        false => MessageVersion::V0,
    };
    let submitted = SubmittedMessage { transaction, tables: &tables, version, pending: &pending };
    let message = submitted.compile(recent)?;

    // The owner's wallet pays for a direct send, and its RPC states a refusal as a code. A Verify
    // that reads a signature buffer fails until the page writes the buffer.
    if !pending.relay && pending.call.signature == SignatureSlot::Inline {
        if let Some(failed) = failed_run(service, &message, &tables).await {
            return Err(failed.into());
        }
    }

    if let Some(target) = pending.migration {
        service.vector_wallets.claim_migration(target, pending.vector);
    }

    // A new key or a signature buffer needs the page's steps first, so that relay goes to
    // `POST /v1/vector-wallets/relay`.
    if pending.relay && pending.call.new_signers.is_empty() && pending.call.signature == SignatureSlot::Inline {
        return Ok(Submitted::Landed { signature: submitted.relay(service, &message, programs).await? });
    }

    let message = SubmittedMessageBytes {
        message_bytes: base64(message.bytes()),
        last_valid_block_height: recent.last_valid_block_height,
        co_signers: pending.call.new_signers.iter().map(base58).collect(),
    };
    let SignatureSlot::Buffer { writer } = pending.call.signature else {
        return Ok(Submitted::Sign { message });
    };

    let buffer = buffer_messages(service, &pending, writer, &signature, &recent).await?;

    Ok(Submitted::Buffered {
        message,
        signature_buffer_messages: buffer.fill,
        close_message_bytes: buffer.close,
        signature_writer: pending.relay.then(|| base58(&writer)),
    })
}

/// The transaction that `submit` lands, before it has a blockhash.
struct SubmittedMessage<'a> {
    transaction: Transaction,
    tables: &'a [LookupTable],
    version: MessageVersion,
    pending: &'a Pending,
}

impl SubmittedMessage<'_> {
    /// The message at `recent`, with the Verify bound to the compiled account flags.
    fn compile(&self, recent: RecentBlockhash) -> Result<WireMessage, ServiceError> {
        let mut transaction = self.transaction.clone();
        let provisional = WireMessage::compile(&transaction, recent.blockhash, self.version, self.tables)?;
        let compiled = provisional.decode(self.tables)?;
        bind_message(&mut transaction, &compiled, &self.pending.verifier, &self.pending.call.nonce).map_err(refused)?;
        let message = WireMessage::compile(&transaction, recent.blockhash, self.version, self.tables)?;
        message.check_size()?;

        Ok(message)
    }

    /// Kora sends `message`. When Kora does not find its blockhash, the message takes a new
    /// `finalized` blockhash and Kora gets it once more. The owner signed the text, which holds no
    /// blockhash, so the owner's signature stays valid.
    async fn relay(
        &self,
        service: &Service,
        message: &WireMessage,
        programs: VectorPrograms,
    ) -> Result<String, ServiceError> {
        match crate::kora::submit_vector(service, message, programs, &[], None).await {
            Err(error) if crate::kora::names_unknown_blockhash(&error) => {
                let message = self.compile(service.chain.refreshed_finalized_blockhash().await?)?;

                crate::kora::submit_vector(service, &message, programs, &[], None).await
            }
            sent => sent,
        }
    }
}

/// The transaction that `submit` lands: the signed call with the relay's or the direct limits and the
/// permissionless preamble in front. It keeps the heap frame of the signed call, which the plan
/// measured, so the transaction lands in the frame that its simulation ran in.
pub(super) fn submitted_transaction(signed: &Transaction, relay: bool, preamble: &[Instruction]) -> Transaction {
    let limits = match relay {
        true => RELAY_BUDGET,
        false => Budget::MAXIMUM,
    };
    let mut transaction = signed.clone();
    transaction.budget = Budget { heap_size: signed.budget.heap_size, ..limits };
    transaction.instructions.splice(0..0, preamble.iter().cloned());

    transaction
}

/// Checks the signature over the previewed text, raw or in its envelope, before the service builds a
/// transaction for it. The check is the one that the verifier of the scheme runs.
fn check_signature(scheme: Scheme, pending: &Pending, message: &[u8], signature: &[u8]) -> Result<(), ServiceError> {
    scheme
        .owner()
        .verify(&pending.call.key, message, signature)
        .map_err(|_| refused("the signature does not match the Vector preview"))
}

struct BufferMessages {
    fill: Vec<String>,
    close: String,
}

/// The messages that open the signature buffer when it does not exist and write the signature into it,
/// and the message that closes it after the Verify lands. The writer signs and pays each.
async fn buffer_messages(
    service: &Service,
    pending: &Pending,
    payer: Address,
    signature: &[u8],
    recent: &intents_chain::RecentBlockhash,
) -> Result<BufferMessages, ServiceError> {
    let buffer = SignatureBuffer::new(pending.verifier, payer)?;
    let held = service.chain.account(&buffer.address, Freshness::Uncached).await?;
    let open = held.is_none().then(|| buffer.open());
    let instructions = open.into_iter().chain(buffer.write(signature)?).collect();

    Ok(BufferMessages {
        fill: vec![compile(payer, instructions, recent, Budget::UNMEASURED)?],
        close: compile(payer, vec![buffer.close()], recent, Budget::UNMEASURED)?,
    })
}

#[cfg(test)]
mod tests {
    use intents_planner::{AccountMeta, DEFAULT_HEAP_SIZE};
    use intents_spec::AccountRole;

    use super::*;

    fn signed(heap_size: u32) -> Transaction {
        let verify = Instruction {
            program: Address([9; 32]),
            accounts: vec![AccountMeta { address: Address([1; 32]), role: AccountRole::WritableSigner }],
            data: vec![1],
        };

        Transaction {
            fee_payer: Address([1; 32]),
            instructions: vec![verify],
            budget: Budget { heap_size, ..Budget::UNMEASURED },
            priority_fee_lamports: 0,
        }
    }

    /// The relay and a direct send each land in the heap frame of the plan, with their own limits.
    #[test]
    fn a_submitted_transaction_keeps_the_heap_frame_of_the_plan() {
        let preamble = [Instruction { program: Address([7; 32]), accounts: Vec::new(), data: Vec::new() }];

        for heap_size in [DEFAULT_HEAP_SIZE, 64 * 1024] {
            let relayed = submitted_transaction(&signed(heap_size), true, &preamble);
            let direct = submitted_transaction(&signed(heap_size), false, &[]);

            assert_eq!(relayed.budget, Budget { heap_size, ..RELAY_BUDGET });
            assert_eq!(direct.budget, Budget { heap_size, ..Budget::MAXIMUM });
            assert_eq!(relayed.instructions.first(), preamble.first());
        }

        assert!(!submitted_transaction(&signed(DEFAULT_HEAP_SIZE), true, &[]).budget.requests_larger_heap());
    }
}
