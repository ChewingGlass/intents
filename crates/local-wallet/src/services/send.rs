//! Signs and sends. Before it signs, the wallet verifies the transaction against its own RPC:
//! every instruction must sit in a segment that the verifier proves, unless the caller lists it as
//! one that it accepts unverified, as an intent with its onchain checks off needs. Such an
//! instruction can use a wallet key only through the development route. The wallet signs only
//! with the keys that the message requires. A relayed
//! transaction ([`Relay`]) takes no such list: the wallet reads its shape itself and signs it with
//! the fee payer's key alone. A co-signer's signature comes only from the caller's `presigned`,
//! even when the wallet holds that key. Such a relay must carry the execute of the text that the
//! caller's owner signed (`bunkerText`), or be a ring shield that only its depositor co-signs. Each
//! spend from
//! the Privacy Rings pool must sit in a shielded segment, and be exactly an instruction that the
//! wallet built from the statement that the segment's intent requires. The notes are hidden
//! onchain, so the key holder is the one party that can check them.

use serde_json::{json, Value};

use sdp_intents_client::message::WireMessage;
use sdp_intents_client::relay::{runs_only_approved_text, runs_only_shield, ApprovedText, Relay};
use std::collections::HashMap;

use sdp_intents_planner::{Instruction, ShieldedSpend, VerifiedTransaction};
use sdp_intents_privacy_rings::pool_program;
use sdp_intents_spec::Address;

use super::fee::FeeDebit;
use crate::error::WalletError;
use crate::state::SigningPolicy;
use crate::{fingerprint, Wallet};

impl Wallet {
    /// A body of `{ "message": base64, "presigned"?: [...], "unverified"?: [positions],
    /// "intents"?: [base64] }`: checks the transaction, signs with each key that the message requires,
    /// and sends. `unverified` lists the instructions that the caller accepts with no proof, which
    /// must be exactly the ones that no segment proves. `intents` are the plan's whole intents and its
    /// `flowIntent`, which a private intent's message and a flow's part render from.
    pub fn send(&self, body: &Value) -> Result<Value, WalletError> {
        self.send_request(crate::requests::parse(body)?)
    }

    pub(crate) fn send_request(&self, request: crate::requests::SendRequest) -> Result<Value, WalletError> {
        self.send_with_policy(request, SigningPolicy::Verified)
    }

    pub(crate) fn development_send(&self, request: crate::requests::SendRequest) -> Result<Value, WalletError> {
        self.send_with_policy(request, self.signing_policy)
    }

    fn send_with_policy(
        &self,
        request: crate::requests::SendRequest,
        policy: SigningPolicy,
    ) -> Result<Value, WalletError> {
        let crate::requests::SendRequest {
            message,
            unverified: accepted,
            intents: known,
            labels: book,
            presigned,
            bunker_text,
            allowed_signers,
        } = request;
        let wire = WireMessage::parse(&message)?;
        let approved = self.check(&wire, &accepted, &known, book.as_ref(), bunker_text.as_ref())?;
        authorized_operation(&approved, policy)?;
        let signing = signing(&approved, |address| self.keys.keypair_of(address).is_some(), policy)?;
        let signers: Vec<_> = signing
            .keys
            .iter()
            .filter(|address| allowed_signers.as_ref().is_none_or(|allowed| allowed.contains(address)))
            .filter_map(|address| self.keys.keypair_of(address))
            .collect();

        approved.fee.check(&self.client, &wire)?;

        let signature = self.client.send_presigned(wire.bytes(), &signers, &presigned)?;
        self.forget(&approved.spent)?;

        Ok(match signing.overridden {
            true => json!({ "signature": signature.to_string(), "override": "unverifiedSigners" }),
            false => json!({ "signature": signature.to_string() }),
        })
    }

    fn check(
        &self,
        wire: &WireMessage,
        accepted: &[usize],
        known: &[Vec<u8>],
        book: Option<&Address>,
        bunker_text: Option<&ApprovedText>,
    ) -> Result<Approved, WalletError> {
        let transaction = self.client.decode(wire)?;
        let fee = FeeDebit::from_message(wire, &transaction)?;
        let relay = Relay::parse(&transaction).map_err(|error| WalletError::refused("relay", error.to_string()))?;

        if relay.as_ref().is_some_and(|relay| !relay.co_signers().is_empty()) {
            let checked = match bunker_text {
                Some(text) => runs_only_approved_text(wire, &transaction, text),
                None => runs_only_shield(&transaction).map_err(|_| {
                    sdp_intents_client::ClientError::Relay(
                        "a relay with co-signers needs the owner's `bunkerText`, or is a ring shield that only its depositor co-signs".to_owned(),
                    )
                }),
            };
            checked.map_err(|error| WalletError::refused("coSigners", error.to_string()))?;
        }

        if relay.is_some() && !accepted.is_empty() {
            return Err(WalletError::refused(
                "unverified",
                "a relayed transaction takes no list of instructions to accept unverified",
            ));
        }

        let known: Vec<&[u8]> = known.iter().map(Vec::as_slice).collect();
        let verified = self.client.inspect(&transaction, &known, book)?;
        let accepted = match relay {
            Some(_) => verified.unverified.as_slice(),
            None => accepted,
        };

        let built = self.built.lock().map_err(|_| WalletError::failed("wallet", "the record of spends is poisoned"))?;
        let pool = Address(pool_program().to_bytes());
        let spent = review(&Review {
            verified: &verified,
            instructions: &transaction.instructions,
            pool,
            accepted,
            built: &built,
        })?;

        // A relay's program checks its instructions onchain, and `Relay::parse` places its fee
        // payer, the one key that signs it.
        let caller_accepted = if relay.is_some() { &[][..] } else { accepted };
        let unverified_signers = caller_accepted
            .iter()
            .filter_map(|position| transaction.instructions.get(*position))
            .flat_map(|instruction| &instruction.accounts)
            .filter(|meta| meta.role.signer())
            .map(|meta| meta.address)
            .collect();

        let checked = !verified.intents.is_empty() || relay.is_some();

        Ok(Approved { spent, relay, required: wire.signers(), unverified_signers, checked, fee })
    }

    fn forget(&self, spent: &[Vec<u8>]) -> Result<(), WalletError> {
        let mut built =
            self.built.lock().map_err(|_| WalletError::failed("wallet", "the record of spends is poisoned"))?;
        spent.iter().for_each(|key| {
            built.remove(key);
        });

        Ok(())
    }
}

/// What the review allows. `spent` holds the fingerprints of the spends that the transaction signs,
/// which the wallet forgets once it sends, so that it signs each spend once. A relay signs with its
/// fee payer's key alone, and any other transaction with the keys of the message's header alone.
/// `unverified_signers` are the signers that the instructions with no proof name.
struct Approved {
    spent: Vec<Vec<u8>>,
    relay: Option<Relay>,
    required: Vec<Address>,
    unverified_signers: Vec<Address>,
    checked: bool,
    fee: FeeDebit,
}

fn authorized_operation(approved: &Approved, policy: SigningPolicy) -> Result<(), WalletError> {
    if !approved.checked && policy == SigningPolicy::Verified {
        return Err(WalletError::refused("noAuthorizedOperation", "the message has no checked operation"));
    }

    Ok(())
}

/// The keys of the wallet that sign, and whether the development override let an unverified
/// instruction name one of them as a signer.
struct Signing {
    keys: Vec<Address>,
    overridden: bool,
}

/// A relay signs with its fee payer's key alone, and any other transaction with the held keys of the
/// message's header. An instruction that no segment proves names no held key as a signer, unless
/// the development route allows it.
fn signing(
    approved: &Approved,
    holds: impl Fn(&Address) -> bool,
    policy: SigningPolicy,
) -> Result<Signing, WalletError> {
    let overridden = approved.unverified_signers.iter().any(&holds);

    if overridden && policy == SigningPolicy::Verified {
        return Err(WalletError::refused(
            "unverifiedSigner",
            "an instruction that no segment proves names a key of the wallet as a signer",
        ));
    }

    let keys = match &approved.relay {
        Some(relay) if holds(relay.fee_payer()) => vec![*relay.fee_payer()],
        Some(_) => {
            return Err(WalletError::refused("unknownFeePayer", "the wallet holds no key of the relay's fee payer"))
        }
        None => approved.required.iter().filter(|address| holds(address)).copied().collect(),
    };

    Ok(Signing { keys, overridden })
}

/// What the wallet reviews before it signs.
struct Review<'r> {
    verified: &'r VerifiedTransaction,
    instructions: &'r [Instruction],
    pool: Address,
    accepted: &'r [usize],
    built: &'r HashMap<Vec<u8>, ShieldedSpend>,
}

/// Every instruction is proven, or accepted by the caller, and every pool instruction is a spend
/// that the wallet built from the statement that its segment requires.
fn review(review: &Review<'_>) -> Result<Vec<Vec<u8>>, WalletError> {
    if review.verified.unverified != review.accepted {
        return Err(WalletError::refused(
            "unverified",
            format!(
                "no segment proves instructions {:?}, and the caller accepted {:?}",
                review.verified.unverified, review.accepted
            ),
        ));
    }

    review
        .instructions
        .iter()
        .enumerate()
        .filter(|(_, instruction)| instruction.program == review.pool)
        .map(|(position, instruction)| review_spend(review, position, instruction))
        .collect()
}

fn review_spend(review: &Review<'_>, position: usize, instruction: &Instruction) -> Result<Vec<u8>, WalletError> {
    let required = review
        .verified
        .intents
        .iter()
        .find(|intent| intent.built.contains(&position))
        .and_then(|intent| intent.spend.as_ref())
        .ok_or_else(|| {
            WalletError::refused(
                "unverifiedSpend",
                format!("instruction {position} spends from the pool, and no intent of the transaction says what it must do"),
            )
        })?;

    let key = fingerprint(instruction);
    let recorded = review.built.get(&key).ok_or_else(|| {
        WalletError::refused("unknownSpend", format!("the wallet did not build the spend at instruction {position}"))
    })?;

    if recorded != required {
        return Err(WalletError::refused(
            "wrongStatement",
            format!("the spend at instruction {position} does not do what its intent requires"),
        ));
    }

    Ok(key)
}

#[cfg(test)]
mod signing_tests {
    use super::*;

    const HELD: Address = Address([1; 32]);
    const OTHER: Address = Address([2; 32]);

    fn approved(unverified_signers: Vec<Address>) -> Approved {
        Approved {
            spent: Vec::new(),
            relay: None,
            required: vec![HELD, OTHER],
            unverified_signers,
            checked: true,
            fee: FeeDebit::for_test(HELD),
        }
    }

    #[test]
    fn verified_signing_refuses_a_message_with_no_operation() {
        let empty = Approved { checked: false, ..approved(Vec::new()) };

        assert_eq!(authorized_operation(&empty, SigningPolicy::Verified).unwrap_err().code, "noAuthorizedOperation");
    }

    #[test]
    fn an_unverified_instruction_names_no_held_signer_without_the_override() {
        let holds = |address: &Address| *address == HELD;

        assert!(signing(&approved(vec![HELD]), holds, SigningPolicy::Verified).is_err());

        let overridden = signing(&approved(vec![HELD]), holds, SigningPolicy::Development).unwrap();
        assert!(overridden.overridden);

        let plain = signing(&approved(vec![OTHER]), holds, SigningPolicy::Verified).unwrap();
        assert_eq!((plain.keys, plain.overridden), (vec![HELD], false));
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_planner::{AccountMeta, ShieldedCircuit, ShieldedNote, VerifiedIntent};
    use sdp_intents_spec::wire::DocumentIdV1;
    use sdp_intents_spec::{AccountRole, ShieldedProtocol};

    use super::*;

    const POOL: Address = Address([9; 32]);
    const SPENDER: Address = Address([1; 32]);
    const OTHER_KEY: Address = Address([2; 32]);

    fn spend(amount: u64) -> ShieldedSpend {
        ShieldedSpend {
            protocol: ShieldedProtocol::PrivacyRings,
            circuit: ShieldedCircuit { id: DocumentIdV1::default(), name: "circuit".into(), proving_keys: [7; 32] },
            spender: SPENDER,
            notes: vec![ShieldedNote { owner: OTHER_KEY, asset: Address([0; 32]), amount, data: Vec::new() }],
            deposits: Vec::new(),
            withdrawals: Vec::new(),
        }
    }

    fn pool_instruction(signer: Address) -> Instruction {
        Instruction {
            program: POOL,
            accounts: vec![AccountMeta { address: signer, role: AccountRole::WritableSigner }],
            data: vec![1, 2, 3],
        }
    }

    fn transfer() -> Instruction {
        Instruction { program: Address([0; 32]), accounts: Vec::new(), data: vec![2, 0, 0, 0] }
    }

    /// The pool instruction at position 1 sits in a shielded segment of instructions 0 to 3.
    fn verified(unverified: Vec<usize>, required: Option<ShieldedSpend>) -> VerifiedTransaction {
        let intent = VerifiedIntent { verify: 0, built: 1..2, segment: 0..3, spend: required };

        VerifiedTransaction { message: String::new(), intents: vec![intent], unverified }
    }

    fn reviewed(
        verified: &VerifiedTransaction,
        instructions: &[Instruction],
        accepted: &[usize],
        built: &HashMap<Vec<u8>, ShieldedSpend>,
    ) -> Result<Vec<Vec<u8>>, String> {
        review(&Review { verified, instructions, pool: POOL, accepted, built }).map_err(|error| error.code.to_owned())
    }

    fn built_with(instruction: &Instruction, spend: ShieldedSpend) -> HashMap<Vec<u8>, ShieldedSpend> {
        HashMap::from([(fingerprint(instruction), spend)])
    }

    #[test]
    fn signs_a_spend_that_it_built_from_the_required_statement() {
        let instructions = [transfer(), pool_instruction(SPENDER), transfer()];
        let built = built_with(&instructions[1], spend(5));

        let signed = reviewed(&verified(Vec::new(), Some(spend(5))), &instructions, &[], &built);

        assert_eq!(signed, Ok(vec![fingerprint(&instructions[1])]));
    }

    /// A transaction with no pool instruction still passes the verifier, so an instruction that no
    /// segment proves is refused.
    #[test]
    fn refuses_an_instruction_that_no_segment_proves() {
        let instructions = [transfer(), transfer(), transfer(), transfer()];

        let refused = reviewed(&verified(vec![3], None), &instructions, &[], &HashMap::new());

        assert_eq!(refused, Err("unverified".to_owned()));
    }

    #[test]
    fn signs_unverified_instructions_only_when_the_caller_lists_exactly_them() {
        let instructions = [transfer(), transfer(), transfer(), transfer(), transfer()];

        assert_eq!(reviewed(&verified(vec![3, 4], None), &instructions, &[3, 4], &HashMap::new()), Ok(Vec::new()));
        assert_eq!(
            reviewed(&verified(vec![3, 4], None), &instructions, &[3], &HashMap::new()),
            Err("unverified".to_owned())
        );
    }

    #[test]
    fn refuses_a_pool_instruction_outside_a_shielded_segment() {
        let instructions = [transfer(), pool_instruction(SPENDER), transfer()];
        let built = built_with(&instructions[1], spend(5));

        assert_eq!(
            reviewed(&verified(Vec::new(), None), &instructions, &[], &built),
            Err("unverifiedSpend".to_owned())
        );
    }

    /// The same data with another signer is another instruction, such as a deposit from another key.
    #[test]
    fn refuses_a_built_spend_whose_accounts_changed() {
        let instructions = [transfer(), pool_instruction(OTHER_KEY), transfer()];
        let built = built_with(&pool_instruction(SPENDER), spend(5));

        assert_eq!(
            reviewed(&verified(Vec::new(), Some(spend(5))), &instructions, &[], &built),
            Err("unknownSpend".to_owned())
        );
    }

    #[test]
    fn refuses_a_spend_built_from_another_statement() {
        let instructions = [transfer(), pool_instruction(SPENDER), transfer()];
        let built = built_with(&instructions[1], spend(5));

        assert_eq!(
            reviewed(&verified(Vec::new(), Some(spend(6))), &instructions, &[], &built),
            Err("wrongStatement".to_owned())
        );
    }
}
