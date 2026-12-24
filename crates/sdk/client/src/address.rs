use intents_spec::Address;
use solana_keypair::Keypair;
use solana_signer::Signer as _;

/// A scratch address that others cannot predict, so that no one can create an account there
/// first. The key of a new keypair comes from the operating system's random source.
pub fn fresh_address() -> Address {
    Address(Keypair::new().pubkey().to_bytes())
}
