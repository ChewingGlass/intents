//! The form of a Vector transaction that its owner reviews. A key that the caller generated for a
//! new account signs only a transaction whose form equals the reviewed one, with the owner's
//! signature where its `Verify` reads it. The onchain verifier then checks that signature over the
//! text that it renders from the same transaction.
//!
//! The form leaves out what `submit` sets after the review: the blockhash, the ComputeBudget
//! instructions, the message account of `Verify`, the envelope and the owner's signature. The message
//! account is a hash of the transaction, and `Verify` fails when it is wrong. The envelope changes
//! only the bytes that the signature covers, so a wrong envelope makes `Verify` fail.
//!
//! [`HeldSignature::locate`] finds the signature as the verifier does. The wallet's verifier gives the
//! scheme. An Ed25519 signature is the last 64 bytes of the `Verify` data. An ML-DSA-44 signature is in
//! the signature buffer at the slot after the nonce account when the verifier owns a 2,420-byte account
//! there, and otherwise it is the last 2,420 bytes. The form keeps the address of the buffer.

use core::fmt;

use intents_owner_schemes::SignatureLocation;
use intents_planner::{Budget, Instruction, Transaction};
use intents_spec::Address;
use intents_vector_text::args::{ENVELOPE_LENGTH, ENVELOPE_START};

use super::VectorWallet;

/// The message account of `Verify` before `bind_message` sets it.
pub const MESSAGE_PLACEHOLDER: Address = Address([255; 32]);
const MESSAGE_ACCOUNT: usize = 1;
/// The account of `Verify` after its nonce slot.
const BUFFER_SLOT: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalError {
    NoVerify,
    NoMessageAccount,
    NoSignature,
    NoEnvelope,
    /// A co-signed transaction pays no priority fee, because the form leaves out the budget.
    PriorityFee,
    /// The `Verify` calls another verifier, or names another Vector account, than the wallet's.
    OtherWallet,
}

impl fmt::Display for ApprovalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::NoVerify => "the transaction has no Vector Verify",
            Self::NoMessageAccount => "the Vector Verify has no message account",
            Self::NoSignature => "the Vector Verify holds no whole owner signature",
            Self::NoEnvelope => "the Vector Verify holds no whole envelope",
            Self::PriorityFee => "a co-signed Vector transaction pays no priority fee",
            Self::OtherWallet => "the Vector Verify is not a call of this wallet's verifier",
        };

        formatter.write_str(text)
    }
}

/// An account as the chain holds it at the buffer slot of `Verify`.
#[derive(Clone, Copy, Debug)]
pub struct SlotAccount<'a> {
    pub owner: Address,
    pub data: &'a [u8],
}

/// Where `Verify` reads the owner's signature. [`HeldSignature::locate`] is its only constructor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldSignature(Held);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    /// The last `len` bytes of the `Verify` data.
    Inline { len: usize },
    /// The data of a signature buffer that the verifier owns.
    Buffer { address: Address, contents: Vec<u8> },
}

impl HeldSignature {
    /// The signature buffer that holds the signature, if one does.
    pub fn buffer(&self) -> Option<Address> {
        match &self.0 {
            Held::Inline { .. } => None,
            Held::Buffer { address, .. } => Some(*address),
        }
    }

    /// The account that [`HeldSignature::locate`] reads for an ML-DSA-44 owner.
    pub fn buffer_slot(transaction: &Transaction) -> Option<Address> {
        verify_of(transaction).ok()?.accounts.get(BUFFER_SLOT).map(|meta| meta.address)
    }

    /// Finds the signature in `transaction` as the verifier of `wallet` does. `slot` is the account at
    /// [`HeldSignature::buffer_slot`], or `None` when it does not exist.
    pub fn locate(
        wallet: &VectorWallet<'_>,
        transaction: &Transaction,
        slot: Option<SlotAccount<'_>>,
    ) -> Result<Self, ApprovalError> {
        let verify = verify_of(transaction)?;
        if verify.program != wallet.verifier
            || verify.accounts.first().map(|meta| meta.address) != Some(wallet.addresses.vector)
        {
            return Err(ApprovalError::OtherWallet);
        }

        let len = match wallet.scheme.signature() {
            SignatureLocation::Inline(len) => return Ok(Self(Held::Inline { len })),
            SignatureLocation::InlineOrBuffer(len) => len,
        };

        let buffer = verify.accounts.get(BUFFER_SLOT).map(|meta| meta.address);
        match (buffer, slot) {
            (Some(address), Some(account)) if account.owner == wallet.verifier && account.data.len() == len => {
                Ok(Self(Held::Buffer { address, contents: account.data.to_vec() }))
            }
            _ => Ok(Self(Held::Inline { len })),
        }
    }
}

fn verify_of(transaction: &Transaction) -> Result<&Instruction, ApprovalError> {
    transaction.instructions.iter().find(|ix| !ix.is_budget()).ok_or(ApprovalError::NoVerify)
}

/// A Vector transaction in its reviewed form. [`ReviewedVector::of_unsigned`] and
/// [`SignedVector::split`] are its only constructors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedVector(Transaction);

impl ReviewedVector {
    /// The form of the unsigned transaction that `prepare` answers and the owner reviews.
    pub fn of_unsigned(transaction: &Transaction) -> Result<Self, ApprovalError> {
        let mut reviewed = Transaction {
            instructions: transaction.instructions.iter().filter(|ix| !ix.is_budget()).cloned().collect(),
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
            ..transaction.clone()
        };
        let verify = reviewed.instructions.first_mut().ok_or(ApprovalError::NoVerify)?;
        verify.accounts.get_mut(MESSAGE_ACCOUNT).ok_or(ApprovalError::NoMessageAccount)?.address = MESSAGE_PLACEHOLDER;

        Ok(Self(reviewed))
    }

    pub fn transaction(&self) -> &Transaction {
        &self.0
    }
}

/// A submitted Vector transaction: its reviewed form, the envelope of the text, and the owner's
/// signature from where `Verify` reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedVector {
    pub reviewed: ReviewedVector,
    pub envelope: Vec<u8>,
    pub signature: Vec<u8>,
}

impl SignedVector {
    pub fn split(transaction: &Transaction, held: &HeldSignature) -> Result<Self, ApprovalError> {
        if transaction.priority_fee_lamports != 0 {
            return Err(ApprovalError::PriorityFee);
        }

        let mut unsigned = transaction.clone();
        let verify = unsigned.instructions.iter_mut().find(|ix| !ix.is_budget()).ok_or(ApprovalError::NoVerify)?;
        let signature = match &held.0 {
            Held::Inline { len } => {
                let start = verify.data.len().checked_sub(*len).ok_or(ApprovalError::NoSignature)?;
                verify.data.split_off(start)
            }
            Held::Buffer { contents, .. } => contents.clone(),
        };
        let length = verify.data.get(ENVELOPE_LENGTH).and_then(|length| <[u8; 2]>::try_from(length).ok());
        let length = usize::from(u16::from_le_bytes(length.ok_or(ApprovalError::NoEnvelope)?));
        let end = ENVELOPE_START.checked_add(length).filter(|end| *end <= verify.data.len());
        let envelope = verify.data.drain(ENVELOPE_START..end.ok_or(ApprovalError::NoEnvelope)?).collect();
        verify.data.splice(ENVELOPE_LENGTH, [0, 0]);

        Ok(Self { reviewed: ReviewedVector::of_unsigned(&unsigned)?, envelope, signature })
    }
}

#[cfg(test)]
mod tests {
    use intents_owner_schemes::Scheme;
    use intents_planner::{AccountMeta, Instruction};
    use intents_spec::AccountRole;
    use intents_vector_text::identity::{VectorIdentityTail, VectorScope};

    use super::super::VectorAddresses;
    use super::*;

    const VERIFIER: Address = Address([9; 32]);
    const VECTOR: Address = Address([1; 32]);
    const BUFFER: Address = Address([6; 32]);
    const ML_DSA_44_SIGNATURE: usize = 2_420;

    struct Owner {
        scheme: Scheme,
        key: &'static [u8],
    }

    const ED25519_OWNER: Owner = Owner { scheme: Scheme::Ed25519, key: &[8; 32] };
    const ML_DSA_44_OWNER: Owner = Owner { scheme: Scheme::MlDsa44, key: &[8; 1_312] };

    fn meta(byte: u8) -> AccountMeta {
        AccountMeta { address: Address([byte; 32]), role: AccountRole::Readonly }
    }

    fn instruction(program: Address, data: Vec<u8>) -> Instruction {
        Instruction { program, accounts: vec![meta(1), meta(2)], data }
    }

    fn wallet(owner: &Owner) -> VectorWallet<'static> {
        VectorWallet {
            addresses: VectorAddresses { vector: VECTOR, system: Address([5; 32]) },
            verifier: VERIFIER,
            scheme: owner.scheme,
            key: owner.key,
            tail: VectorIdentityTail { scope: VectorScope::Own, index: 0 },
            nonce: [3; 32],
        }
    }

    /// The unsigned transaction of `prepare`. A buffered `Verify` names the buffer at slot 4.
    fn unsigned(buffered: bool) -> Transaction {
        let mut verify = instruction(VERIFIER, [&[0; 11][..], &[1, 2]].concat());
        verify.accounts[MESSAGE_ACCOUNT].address = MESSAGE_PLACEHOLDER;
        verify.accounts.extend([meta(3), meta(1)]);
        verify.accounts.push(AccountMeta { address: if buffered { BUFFER } else { Address([7; 32]) }, ..meta(0) });

        Transaction {
            fee_payer: Address([3; 32]),
            instructions: vec![verify, instruction(Address([8; 32]), vec![0]), instruction(Address([8; 32]), vec![1])],
            budget: Budget { compute_unit_limit: 200_000, ..Budget::MAXIMUM },
            priority_fee_lamports: 0,
        }
    }

    /// The signed transaction that `submit` builds: `inline` after the data, a bound message account
    /// and another budget.
    fn submitted(buffered: bool, inline: &[u8]) -> Transaction {
        let mut submitted = Transaction { budget: Budget::MAXIMUM, ..unsigned(buffered) };
        submitted.instructions[0].data.extend_from_slice(inline);
        submitted.instructions[0].accounts[MESSAGE_ACCOUNT].address = Address([7; 32]);

        submitted
    }

    fn reviewed(buffered: bool) -> ReviewedVector {
        ReviewedVector::of_unsigned(&unsigned(buffered)).unwrap()
    }

    fn located(owner: &Owner, transaction: &Transaction, slot: Option<SlotAccount<'_>>) -> HeldSignature {
        HeldSignature::locate(&wallet(owner), transaction, slot).unwrap()
    }

    fn split(
        owner: &Owner,
        transaction: &Transaction,
        slot: Option<SlotAccount<'_>>,
    ) -> Result<SignedVector, ApprovalError> {
        SignedVector::split(transaction, &located(owner, transaction, slot))
    }

    /// An account at slot 4 that the verifier owns, holding `data`.
    fn buffer(data: &[u8]) -> Option<SlotAccount<'_>> {
        Some(SlotAccount { owner: VERIFIER, data })
    }

    #[test]
    fn an_ed25519_signature_is_the_last_64_bytes() {
        let signed = split(&ED25519_OWNER, &submitted(false, &[4; 64]), None).unwrap();

        assert_eq!((signed.reviewed, signed.signature), (reviewed(false), vec![4; 64]));
        assert!(signed.envelope.is_empty());
    }

    /// Even an account that looks like a buffer leaves an Ed25519 signature inline.
    #[test]
    fn an_ed25519_owner_has_no_buffer() {
        let contents = [6; ML_DSA_44_SIGNATURE];
        let transaction = submitted(true, &[4; 64]);
        let held = located(&ED25519_OWNER, &transaction, buffer(&contents));

        assert_eq!(held.buffer(), None);
        assert_eq!(SignedVector::split(&transaction, &held).unwrap().signature, vec![4; 64]);
    }

    #[test]
    fn an_inline_ml_dsa_44_signature_is_the_last_2420_bytes() {
        let inline = [4; ML_DSA_44_SIGNATURE];
        let signed = split(&ML_DSA_44_OWNER, &submitted(false, &inline), None).unwrap();

        assert_eq!((signed.reviewed, signed.signature), (reviewed(false), inline.to_vec()));
    }

    /// The buffer keeps its address in the form. Its data is the signature.
    #[test]
    fn a_buffered_ml_dsa_44_signature_is_the_buffer_data() {
        let contents = [4; ML_DSA_44_SIGNATURE];
        let transaction = submitted(true, &[]);
        let held = located(&ML_DSA_44_OWNER, &transaction, buffer(&contents));
        assert_eq!(HeldSignature::buffer_slot(&transaction), Some(BUFFER));
        assert_eq!(held.buffer(), Some(BUFFER));

        let signed = SignedVector::split(&transaction, &held).unwrap();
        assert_eq!((signed.reviewed, signed.signature), (reviewed(true), contents.to_vec()));
    }

    /// The verifier reads an account of another owner or size as no buffer, so the signature must be
    /// inline. The form then differs from the reviewed one.
    #[test]
    fn an_account_that_is_no_buffer_leaves_the_signature_inline() {
        let short = [4; ML_DSA_44_SIGNATURE - 1];
        let long = [4; ML_DSA_44_SIGNATURE];
        let transaction = submitted(true, &[]);
        let foreign = Some(SlotAccount { owner: Address([2; 32]), data: &long });
        for slot in [None, buffer(&short), foreign] {
            assert_eq!(located(&ML_DSA_44_OWNER, &transaction, slot).buffer(), None);
            assert_eq!(split(&ML_DSA_44_OWNER, &transaction, slot), Err(ApprovalError::NoSignature));
        }
    }

    /// A buffered `Verify` that also holds an inline signature has another form.
    #[test]
    fn a_buffer_and_an_inline_signature_change_the_form() {
        let contents = [4; ML_DSA_44_SIGNATURE];
        let signed = split(&ML_DSA_44_OWNER, &submitted(true, &contents), buffer(&contents)).unwrap();

        assert_ne!(signed.reviewed, reviewed(true));
    }

    #[test]
    fn another_verifier_or_vector_account_is_refused() {
        let mut called = submitted(false, &[4; 64]);
        called.instructions[0].program = Address([2; 32]);
        let mut named = submitted(false, &[4; 64]);
        named.instructions[0].accounts[0] = meta(2);
        for transaction in [called, named] {
            let refused = HeldSignature::locate(&wallet(&ED25519_OWNER), &transaction, None);
            assert_eq!(refused, Err(ApprovalError::OtherWallet));
        }
    }

    /// The envelope leaves the form, so an enveloped submit has the form that the owner reviewed.
    #[test]
    fn an_enveloped_submit_has_the_reviewed_form_and_its_envelope() {
        let mut enveloped = submitted(false, &[4; 64]);
        enveloped.instructions[0].data.splice(2..4, [3, 0]);
        enveloped.instructions[0].data.splice(4..4, [1, 5, 6]);
        let signed = split(&ED25519_OWNER, &enveloped, None).unwrap();

        assert_eq!(signed.reviewed, reviewed(false));
        assert_eq!((signed.envelope, signed.signature), (vec![1, 5, 6], vec![4; 64]));

        let mut truncated = submitted(false, &[4; 64]);
        truncated.instructions[0].data.splice(2..4, [10, 0]);
        assert_eq!(split(&ED25519_OWNER, &truncated, None), Err(ApprovalError::NoEnvelope));
    }

    /// A changed instruction, fee payer or account changes the form. A priority fee is refused.
    #[test]
    fn every_other_change_changes_the_form() {
        let form = |transaction: &Transaction| split(&ED25519_OWNER, transaction, None).map(|signed| signed.reviewed);

        let mut appended = submitted(false, &[4; 64]);
        appended.instructions.push(instruction(Address([6; 32]), vec![]));
        let mut written = submitted(false, &[4; 64]);
        written.instructions[2].accounts[0].role = AccountRole::Writable;
        let paid_by_another = Transaction { fee_payer: Address([5; 32]), ..submitted(false, &[4; 64]) };
        for changed in [appended, written, paid_by_another] {
            assert_ne!(form(&changed).unwrap(), reviewed(false));
        }

        let priced = Transaction { priority_fee_lamports: 1, ..submitted(false, &[4; 64]) };
        assert_eq!(form(&priced), Err(ApprovalError::PriorityFee));
    }
}
