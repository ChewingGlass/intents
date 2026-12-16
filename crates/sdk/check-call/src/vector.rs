mod approved;
mod call;
mod message;
mod signed_text;
mod wallet;

pub use intents_bunker_text::{MessageAge, RelayFee, CLOCK_SKEW_SECONDS};

pub use approved::{
    ApprovalError, HeldSignature, ReviewedVector, SignedVector, SlotAccount, MESSAGE_PLACEHOLDER, ML_DSA_44_SIGNATURE,
};
pub(crate) use call::TRANSFER;
pub use call::{
    flow_text, signature_buffer, step_text_hash, GuardAccounts, SignatureSlot, VectorCall, VectorCallError,
    VectorCancel, VectorTerms,
};
pub use message::bind_message;
pub use signed_text::{signed_form_json, SignedText, SignedTextError};
pub use wallet::{
    derive_wallet, initialize, initialize_steps, pause_address, verifier_paused, VectorAddresses, VectorLane,
    VectorPrograms, VectorWallet, MAINNET_VECTOR,
};
