mod approved;
mod direct_args;
mod instructions;
mod message;
mod signed_text;
mod transaction;
mod wallet;

pub use intents_vector_text::{MessageAge, CLOCK_SKEW_SECONDS};

pub use approved::{
    ApprovalError, HeldSignature, ReviewedVector, SignedVector, SlotAccount, MESSAGE_PLACEHOLDER, ML_DSA_44_SIGNATURE,
};
pub use direct_args::{CheckDirectView, DirectArgsView};
pub(crate) use instructions::TRANSFER;
pub use message::bind_message;
pub use signed_text::{signed_form_json, SignedText, SignedTextError};
pub use transaction::{
    CallError, CancelPayment, RelayFee, SignatureSlot, SignedTextParts, VectorTerms, VectorTransaction,
};
pub use wallet::{
    derive_wallet, initialize, initialize_steps, pause_address, signature_buffer, verifier_paused, GuardAccounts,
    VectorAddresses, VectorLane, VectorPrograms, VectorWallet, MAINNET_VECTOR,
};
