use sdp_intents_engine::{Chain, Payers};
use sdp_intents_spec::Address;

use crate::plan::{plan_message, MessageHeader};
use crate::shielded::{self};
use crate::{PlanError, Transaction};
use sdp_intents_render::MessagePart;

use super::decode::{account, decode_all, full_intent, WholeIntent};
use super::flow::{resolve_flow, FlowResolved};
use super::message::{part, Labeled};
use super::{DecodedVerify, Part, Rendered, VerifiedIntent, VerifiedTransaction, VerifyError, VerifyStep, RENT_PAYER};
/// Verifies `transaction` against `chain`, which holds the accounts that earlier steps asked for.
/// `known` holds the intents that the caller knows, such as the ones of its plan request. A private
/// intent goes onchain with its private inputs blanked, so the message renders from the one of
/// `known` that blanks to the onchain bytes.
pub fn verify_transaction<C: Chain>(
    transaction: &Transaction,
    chain: &C,
    known: &[&[u8]],
) -> Result<VerifyStep, VerifyError> {
    verify_transaction_labeled(transaction, chain, known, None)
}

/// [`verify_transaction`] for a signer with a book: each message prints the book's labels, as the
/// planner renders them (`crate::labels`).
pub fn verify_transaction_labeled<C: Chain>(
    transaction: &Transaction,
    chain: &C,
    known: &[&[u8]],
    book: Option<&Address>,
) -> Result<VerifyStep, VerifyError> {
    verify_transaction_labeled_with_fee(transaction, chain, known, book, transaction.fee())
}

/// Verifies a transaction with the fee estimate calculated from its message header.
pub fn verify_transaction_labeled_with_fee<C: Chain>(
    transaction: &Transaction,
    chain: &C,
    known: &[&[u8]],
    book: Option<&Address>,
    fee_lamports: u64,
) -> Result<VerifyStep, VerifyError> {
    TransactionReview::parse(transaction)?.verify(chain, known, book, fee_lamports)
}

struct TransactionReview<'t> {
    transaction: &'t Transaction,
    verifies: Vec<DecodedVerify<'t>>,
    rent_payer: Address,
}

pub(super) struct ResolvedVerify<'v, 't> {
    pub(super) verify: &'v DecodedVerify<'t>,
    pub(super) intent: Option<WholeIntent>,
}

struct CheckedPart<'v, 't, P> {
    verify: &'v DecodedVerify<'t>,
    part: P,
}

impl<'t> TransactionReview<'t> {
    fn parse(transaction: &'t Transaction) -> Result<Self, VerifyError> {
        let verifies = decode_all(transaction)?;
        let rent_payer = verifies.first().map(|verify| account(verify, RENT_PAYER)).transpose()?;

        if verifies.iter().any(|verify| account(verify, RENT_PAYER).ok() != rent_payer) {
            return Err(VerifyError::PayersDiffer);
        }

        let expires_at = verifies.first().map(|verify| verify.expires_at);

        if verifies.iter().any(|verify| Some(verify.expires_at) != expires_at) {
            return Err(VerifyError::ExpiriesDiffer);
        }

        let rent_payer = rent_payer.unwrap_or(transaction.fee_payer);

        Ok(Self { transaction, verifies, rent_payer })
    }

    fn verify<C: Chain>(
        self,
        chain: &C,
        known: &[&[u8]],
        book: Option<&Address>,
        fee_lamports: u64,
    ) -> Result<VerifyStep, VerifyError> {
        let payers = Payers { fee: &self.transaction.fee_payer, rent: &self.rent_payer };
        let signers = self.transaction.signers();
        let resolved = self
            .verifies
            .iter()
            .map(|verify| full_intent(verify, chain, known).map(|intent| ResolvedVerify { verify, intent }))
            .collect::<Result<Vec<_>, _>>()?;
        let parts = resolved
            .iter()
            .map(|ResolvedVerify { verify, intent }| {
                let whole = intent.as_ref().map(|whole| whole.bytes.as_slice());

                part(
                    verify,
                    whole,
                    payers,
                    chain,
                    Labeled { book, signers: &signers, hints: None, column: sdp_intents_render::Column::Message },
                )
                .map(|part| CheckedPart { verify, part })
            })
            .collect::<Result<Vec<_>, _>>()?;

        let flow = resolve_flow(&resolved, payers, chain, known)?;
        let flow_missing = match &flow {
            FlowResolved::Missing(addresses) => addresses.as_slice(),
            FlowResolved::None | FlowResolved::Part(_) => &[],
        };

        let missing: Vec<Address> = parts
            .iter()
            .filter_map(|part| match &part.part {
                Part::Missing(addresses) => Some(addresses.as_slice()),
                Part::Rendered(_) => None,
            })
            .chain([flow_missing])
            .flatten()
            .fold(Vec::new(), |mut missing, address| {
                if !missing.contains(address) {
                    missing.push(*address);
                }

                missing
            });

        if !missing.is_empty() {
            return Ok(VerifyStep::Fetch(missing));
        }

        let rendered = parts
            .into_iter()
            .map(|CheckedPart { verify, part }| match part {
                Part::Rendered(part) => Ok(CheckedPart { verify, part: *part }),
                Part::Missing(_) => Err(VerifyError::BadSegment(verify.position)),
            })
            .collect::<Result<Vec<_>, _>>()?;

        self.finish(rendered, flow, fee_lamports)
    }

    fn finish(
        &self,
        rendered: Vec<CheckedPart<'_, 't, Rendered>>,
        flow: FlowResolved,
        fee_lamports: u64,
    ) -> Result<VerifyStep, VerifyError> {
        let cluster = rendered.first().map(|record| record.part.cluster);

        if rendered.iter().any(|record| Some(record.part.cluster) != cluster) {
            return Err(PlanError::ClustersDiffer.into());
        }

        rendered.iter().try_for_each(|CheckedPart { verify, part }| match &part.shielded {
            Some(shielded) => {
                let built = self
                    .transaction
                    .instructions
                    .get(verify.built.clone())
                    .ok_or(VerifyError::BadSegment(verify.position))?;

                shielded::check_built(built, &shielded.spend, shielded.pool, self.rent_payer).map_err(VerifyError::from)
            }
            None => Ok(()),
        })?;

        let parts: Vec<MessagePart> = rendered.iter().map(|record| record.part.part.clone()).collect();
        let header = MessageHeader {
            cluster: cluster.as_ref(),
            fee_lamports,
            flow: if let FlowResolved::Part(part) = &flow { Some(part) } else { None },
        };

        let in_segment = |position: &usize| self.verifies.iter().any(|verify| verify.segment.contains(position));
        let unverified = (0..self.transaction.instructions.len())
            .filter(|position| !in_segment(position))
            .filter(|position| {
                self.transaction.instructions.get(*position).is_some_and(|instruction| !instruction.is_budget())
            })
            .collect();

        Ok(VerifyStep::Done(Box::new(VerifiedTransaction {
            message: plan_message(&header, &parts),
            intents: rendered
                .into_iter()
                .map(|CheckedPart { verify, part }| VerifiedIntent {
                    verify: verify.position,
                    built: verify.built.clone(),
                    segment: verify.segment.clone(),
                    spend: part.shielded.map(|shielded| shielded.spend),
                })
                .collect(),
            unverified,
        })))
    }
}
