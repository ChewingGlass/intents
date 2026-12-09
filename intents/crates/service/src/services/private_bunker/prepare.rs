//! `POST /v1/bunker/private/prepare`: a shield or a transfer of a bunker owner, before the owner
//! signs. The answer holds the text that the owner's wallet shows, the padded bytes that it signs,
//! the spend circuit's inputs with the owner's key in place of the signature, and the call.
//!
//! `action` is `{ "kind": "shield", "mint", "amount", "depositor" }`, a deposit from the
//! depositor's account, or `{ "kind": "transfer", "mint", "amount", "recipient" }`, a note for
//! another owner of the pool. The depositor co-signs the shield, and the text names it. A relayer's
//! key pays only the fee, so the relay checks refuse it as the depositor, and so does this request.

use serde_json::{json, Value};

use sdp_intents_client::bunker::RecentSlot;
use sdp_intents_client::json::base64;
use sdp_intents_private_earn_spike::bunker::chain::recent_slot;
use sdp_intents_private_earn_spike::bunker::notes::{BunkerNote, RECOVERY_FIELDS};
use sdp_intents_private_earn_spike::bunker::owner::BunkerOwner;
use sdp_intents_private_earn_spike::bunker::program::{self as private, user_record};
use sdp_intents_private_earn_spike::bunker::prove::{CircuitInputs, PROOF_LEN};
use sdp_intents_private_earn_spike::bunker::spend::{private_arg, Payee, ShieldText, SpendPlan, RECORDS_AT};
use sdp_intents_private_earn_spike::bunker::tree::UserTree;
use sdp_intents_private_earn_spike::bunker::witness::{padded_text, SpendWitness};
use sdp_intents_private_earn_spike::ring::{Deposit, RingSpend};
use sdp_intents_private_earn_spike::Rpc;
use spr_client::user_registry::resolve_registered_address;
use spr_client::{fetch_asset_id, SolanaRpc, SprIndexer};
use spr_interface::pda;
use spr_keypair::ShieldedAddress;
use spr_transaction::Mint;

use super::{call_json, invalid, owner_of, parsed, solana_address, text, PrivateBunker};
use crate::error::ServiceError;
use sdp_intents_spec::mint::{mint_decimals, MintAccount};
use sdp_intents_spec::Address as SpecAddress;

/// How long a prepared spend stays valid: the owner signs, and the page proves, within it.
const VALID_SECONDS: u64 = 600;
/// The notes that one spend consumes at most, as the circuits allow.
const MAX_NOTES: usize = 4;
/// The length of the `private` argument: the proof, the user tree's root, and the recovery records.
const PRIVATE_ARG_LEN: usize = RECORDS_AT + 32 * RECOVERY_FIELDS;
/// The bytes from the proof to the end of a spend call: the `private` argument, then the `recent` slot.
const PROOF_AND_AFTER: usize = PRIVATE_ARG_LEN + core::mem::size_of::<u64>();

pub struct Request {
    owner: BunkerOwner,
    fee_payer: solana_address::Address,
    action: Action,
}

enum Action {
    Shield { mint: solana_address::Address, amount: u64, depositor: solana_address::Address },
    Transfer { mint: solana_address::Address, amount: u64, recipient: solana_address::Address },
}

/// A spend before the owner signs, and the texts that it names.
struct Built {
    spend: RingSpend,
    signed: String,
    public: String,
    recipient: Option<ShieldedAddress>,
}

#[derive(Clone, Copy)]
struct SpendTarget {
    tree_id: u16,
    expiry: u64,
}

impl Request {
    pub fn read(body: crate::requests::private_bunker::PrepareRequest) -> Result<Self, ServiceError> {
        use crate::requests::private_bunker::Action as RequestedAction;
        let asset = body.action.asset();
        let mint = solana_address(&asset.mint, "action.mint")?;
        let amount = asset.amount.number()?;
        if amount == 0 {
            return Err(invalid("action.amount"));
        }

        let fee_payer = solana_address(&body.fee_payer, "feePayer")?;
        let action = match body.action {
            RequestedAction::Shield { depositor, .. } => {
                let depositor = solana_address(&depositor, "action.depositor")?;
                if depositor == fee_payer {
                    return Err(ServiceError::invalid_request(
                        "`action.depositor` is the fee payer: a relayer's key pays only the fee, so another account deposits",
                    ));
                }

                Action::Shield { mint, amount, depositor }
            }
            RequestedAction::Transfer { recipient, .. } => {
                Action::Transfer { mint, amount, recipient: solana_address(&recipient, "action.recipient")? }
            }
        };

        Ok(Self { owner: owner_of(&body.credentials)?, fee_payer, action })
    }

    pub fn prepare(self, config: &PrivateBunker) -> Result<Value, String> {
        let rpc = Rpc::new(&config.rpc);
        let recent = recent_slot(&rpc)?;
        let built = self.build(config, &rpc, &recent)?;
        let padded = padded_text(&built.signed)?;
        let public = padded_text(&built.public)?;

        let tree = UserTree::new(config.registered_leaves(&rpc)?)?;
        let witness = SpendWitness::new(&self.owner, &tree, &built.spend, &public, built.recipient.as_ref())?;
        let private = private_arg(&[0; PROOF_LEN], &witness.users_root, &witness.records);

        let call = match (&self.action, &built.recipient) {
            (Action::Transfer { recipient, .. }, Some(_)) => {
                let record = user_record(recipient);
                let spend = &built.spend;
                private::transfer_private(
                    &spend.accounts,
                    &spend.data,
                    &private,
                    &witness.root_registration,
                    &record,
                    recent.slot,
                )
            }
            _ => private::shield_private(
                &built.spend.accounts,
                &built.spend.data,
                &private,
                &witness.root_registration,
                recent.slot,
            ),
        };
        let call = call.ok_or("the call does not fit")?;

        // The page puts the owner's signature in place of this one, which only has to parse.
        let mut placeholder = [0u8; 64];
        placeholder.get_mut(..32).ok_or("a signature has 64 bytes")?.copy_from_slice(self.owner.key().as_ref());
        let inputs = CircuitInputs::spend(&self.owner.key(), &placeholder, &padded, witness)?;

        Ok(json!({
            "text": built.signed,
            "message": base64(&padded),
            "circuit": inputs.circuit(),
            "inputs": parsed(&inputs.to_json()?).map_err(|error| error.message)?,
            "call": call_json(&call, PROOF_AND_AFTER).map_err(|error| error.message)?,
        }))
    }

    fn build(&self, config: &PrivateBunker, rpc: &Rpc, recent: &RecentSlot) -> Result<Built, String> {
        let solana = SolanaRpc::new(config.rpc.clone());
        let indexer = SprIndexer::new(&config.indexer);
        let target = SpendTarget { tree_id: tree_id(config)?, expiry: now().saturating_add(VALID_SECONDS) };

        match self.action {
            Action::Shield { mint, amount, depositor } => {
                let token = Token::read(rpc, &solana, mint)?;
                let deposit = Deposit {
                    mint,
                    asset_id: token.mint.asset_id,
                    amount,
                    authority: depositor,
                    token_program: token.program,
                };
                let (deposits, outputs) = ([deposit], [(token.mint, amount)]);
                let plan = self.plan(&[], &deposits, &outputs, None, target);
                let draft = plan.draft(&indexer)?;
                let shield = ShieldText {
                    amount,
                    decimals: token.decimals,
                    mint: &mint,
                    depositor: &depositor,
                    cluster: &config.cluster,
                    expiry: draft.expiry(),
                    recent: *recent,
                };
                let signed = shield.render();
                let spend = plan.prove(draft, [0; 32], &indexer, &config.prover)?;

                Ok(Built { spend, public: signed.clone(), signed, recipient: None })
            }
            Action::Transfer { mint, amount, recipient } => {
                self.transfer(config, rpc, (mint, amount, recipient), target, recent)
            }
        }
    }

    fn transfer(
        &self,
        config: &PrivateBunker,
        rpc: &Rpc,
        (mint, amount, recipient): (solana_address::Address, u64, solana_address::Address),
        target: SpendTarget,
        recent: &RecentSlot,
    ) -> Result<Built, String> {
        let solana = SolanaRpc::new(config.rpc.clone());
        let indexer = SprIndexer::new(&config.indexer);
        let token = Token::read(rpc, &solana, mint)?;

        let notes = covering(config.unspent_notes(rpc, &self.owner, &[token.mint], target.tree_id)?, amount)?;
        let held = notes.iter().try_fold(0u64, |sum, note| sum.checked_add(note.amount)).ok_or("the notes overflow")?;
        let change = held.checked_sub(amount).ok_or("the owner holds too little")?;
        let outputs: Vec<(Mint, u64)> = (change > 0).then_some((token.mint, change)).into_iter().collect();

        let address = resolve_registered_address(&solana, recipient).map_err(text)?.address;
        let payee = Payee { address, mint: token.mint, amount };
        let plan = self.plan(&notes, &[], &outputs, Some(&payee), target);
        let draft = plan.draft(&indexer)?;
        let expiry = draft.expiry();
        let spend = plan.prove(draft, [0; 32], &indexer, &config.prover)?;
        let texts = payee.texts(&config.cluster, expiry, recent, &spend)?;

        Ok(Built { spend, signed: texts.signed, public: texts.public, recipient: Some(address) })
    }

    fn plan<'a>(
        &'a self,
        notes: &'a [BunkerNote],
        deposits: &'a [Deposit],
        outputs: &'a [(Mint, u64)],
        payee: Option<&'a Payee>,
        target: SpendTarget,
    ) -> SpendPlan<'a> {
        SpendPlan {
            owner: &self.owner,
            notes,
            withdrawals: &[],
            deposits,
            outputs,
            payee,
            payer: self.fee_payer,
            tree_id: target.tree_id,
            expiry: target.expiry,
        }
    }
}

/// A mint as a spend moves it: the pool's mint with its id, its token program, and its decimals.
struct Token {
    mint: Mint,
    program: solana_address::Address,
    decimals: u8,
}

impl Token {
    fn read(rpc: &Rpc, solana: &SolanaRpc, mint: solana_address::Address) -> Result<Self, String> {
        let account = rpc.client().get_account(&mint).map_err(text)?;
        let owner = SpecAddress(account.owner.to_bytes());
        let mint_account = MintAccount { owner: &owner, data: &account.data };
        let decimals =
            mint_decimals(&SpecAddress(mint.to_bytes()), Some(mint_account)).ok_or("the mint is not a mint")?;
        let asset_id = fetch_asset_id(solana, mint).map_err(text)?;

        Ok(Self { mint: Mint::new(mint, asset_id), program: account.owner, decimals })
    }
}

/// The largest notes first, until they cover `amount`.
fn covering(mut notes: Vec<BunkerNote>, amount: u64) -> Result<Vec<BunkerNote>, String> {
    notes.sort_by_key(|note| std::cmp::Reverse(note.amount));

    let mut chosen = Vec::new();
    let mut held = 0u64;
    for note in notes.into_iter().take(MAX_NOTES) {
        if held >= amount {
            break;
        }

        held = held.saturating_add(note.amount);
        chosen.push(note);
    }

    match held >= amount {
        true => Ok(chosen),
        false => Err(format!("the owner's {MAX_NOTES} largest notes hold {held}, less than {amount}")),
    }
}

/// The id of the pool tree that new notes go into.
pub fn tree_id(config: &PrivateBunker) -> Result<u16, String> {
    (0..=u16::MAX).find(|id| pda::tree(*id) == config.tree).ok_or_else(|| format!("no tree id names {}", config.tree))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shield whose depositor is the fee payer is refused before any read, because a relayer's
    /// key pays only the fee.
    #[test]
    fn a_shield_from_the_fee_payer_is_refused() {
        let payer = solana_address::Address::new_from_array([5; 32]).to_string();
        let body = |depositor: &str| {
            serde_json::from_value::<crate::requests::private_bunker::PrepareRequest>(serde_json::json!({
                "owner": payer, "derivation": "", "feePayer": payer,
                "action": { "kind": "shield", "mint": payer, "amount": "1", "depositor": depositor },
            }))
            .unwrap()
        };

        let refused = Request::read(body(&payer)).err().map(|error| error.message).unwrap_or_default();
        assert!(refused.contains("`action.depositor` is the fee payer"), "{refused}");
        let other = solana_address::Address::new_from_array([6; 32]).to_string();
        let read = Request::read(body(&other)).err().map(|error| error.message).unwrap_or_default();
        assert!(!read.contains("depositor"), "{read}");
    }

    #[test]
    fn the_proof_offset_names_the_proof_of_a_spend_call() {
        let proof = [7u8; PROOF_LEN];
        let private = private_arg(&proof, &[1; 32], &[[3; 32]; RECOVERY_FIELDS]);
        let calls = [
            private::shield_private(&[], &[2; 40], &private, &solana_address::Address::new_from_array([5; 32]), 99)
                .unwrap(),
            private::transfer_private(
                &[],
                &[2; 40],
                &private,
                &solana_address::Address::new_from_array([5; 32]),
                &solana_address::Address::new_from_array([4; 32]),
                99,
            )
            .unwrap(),
        ];

        for call in calls {
            let json = call_json(&call, PROOF_AND_AFTER).unwrap();
            let at = usize::try_from(json["proofOffset"].as_u64().unwrap()).unwrap();

            assert_eq!(call.data[at..at + PROOF_LEN], proof);
        }
    }
}
