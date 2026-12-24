//! The signature buffer: a PDA of the verifier that holds the owner's signature for a transaction
//! that cannot. `intents_owner_schemes::SignatureLocation` says which schemes take one.

pub const SIGNATURE_BUFFER_SEED: &[u8] = b"signature";
