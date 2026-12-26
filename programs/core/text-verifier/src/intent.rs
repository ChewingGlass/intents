//! `Verify` of an intent: the calls that the `Passthrough` runs as the wallet, the registry check
//! that renders their text, and the owner's signature over that text and the suffix.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_spec::registry::checks::BundleForm;
use intents_vector_text::args::IntentCheck;
use intents_vector_text::calls::PassedCalls;
use intents_vector_text::shape::Shape;
use intents_vector_text::transaction::Transaction;
use intents_vector_text::vector::VectorHeader;
use intents_vector_text::wallet::Wallet;
use intents_vector_text::{vector_message_suffix, VectorTextError};

use crate::account::{wallet, NonceOrVector, VectorAccount};
use crate::instructions::VerifyAccounts;
use crate::owner::OwnerSignature;
use crate::registry::{registry_tail, RegistryCheck};
use crate::VerifierProgram;

pub fn verify<P: VerifierProgram>(
    verify: &VerifyAccounts<'_, P>,
    transaction: &Transaction<'_>,
    request: IntentCheck<'_>,
    owner: OwnerSignature<'_>,
) -> Result<()> {
    let VerifyAccounts { vector, nonce_or_vector, remaining, .. } = *verify;
    let tail = registry_tail::<P>(remaining)?;

    let wallet = wallet(vector)?;
    let shape = Shape::check(transaction, &P::DEPLOYMENT, vector.address(), nonce_or_vector.address())?;
    let nonce = effective_nonce(&wallet, shape.has_lane().then_some(nonce_or_vector))?;
    let calls = passed_calls(&shape, &wallet, tail)?;

    let check = RegistryCheck { tail, principal: wallet.system() };

    let text = match (request, calls) {
        (IntentCheck::Render, PassedCalls::Execute(call)) => check.render(&call, BundleForm::Steps)?,
        (IntentCheck::Render, PassedCalls::NotOneExecute { indexed }) => {
            check.render_fully(&indexed, BundleForm::Steps)?
        }
        (IntentCheck::Direct(direct), PassedCalls::Direct { indexed, authority, closes_vector }) => {
            if closes_vector {
                require_unmigrated(vector)?;
            }

            check.direct(&indexed, &authority, direct)?
        }
        (IntentCheck::Render, PassedCalls::Direct { .. })
        | (IntentCheck::Direct(_), PassedCalls::Execute(_) | PassedCalls::NotOneExecute { .. }) => {
            return Err(ProgramError::InvalidInstructionData);
        }
    };

    let suffix = vector_message_suffix(P::CLUSTER, &nonce);

    owner.check(vector, [&text, suffix.as_bytes()])
}

/// The calls of the `Passthrough` over the tail, which the registry check reads by index.
pub fn passed_calls(shape: &Shape<'_>, wallet: &Wallet, tail: &[AccountView]) -> Result<PassedCalls> {
    let addresses: Vec<&Address> = tail.iter().map(AccountView::address).collect();

    PassedCalls::extract(shape, wallet, &addresses)
}

/// Refuses a `Close` of a Vector account that `Migrate` moved. Vector lets the first key create
/// the address again, and with it the system wallet and all that it holds or controls. The seed
/// commits to the whole stored key, scope tail included, so a `Migrate` that changes only the scope
/// also makes every later `Close` fail. `Withdraw` still moves the lamports out.
fn require_unmigrated<P: VerifierProgram>(vector: &VectorAccount<P>) -> Result<()> {
    require!(!VectorHeader::is_migrated(&vector.data()?)?, VectorTextError::MigratedClose);

    Ok(())
}

/// The nonce that the text signs: the main nonce, or the hash of the lane's nonce with it.
pub fn effective_nonce<P: VerifierProgram>(wallet: &Wallet, lane: Option<&NonceOrVector<P>>) -> Result<[u8; 32]> {
    let Some(lane) = lane else { return Ok(wallet.main_nonce()) };

    wallet.lane_nonce(lane.address(), &lane.data()?)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use intents_owner_schemes::offchain::{v0_wire, EnvelopeError, MessageFormat, SignedForm};
    use intents_spec::registry::checks::MAX_CHECKED_TEXT_LEN;
    use intents_vector_text::Cluster;

    use super::*;

    /// A v0 off-chain message of format 0 holds at most 1,232 bytes with its preamble. The longest
    /// text fits with one or two signers, and each signer adds 32 bytes.
    #[test]
    fn the_longest_text_fits_an_offchain_message_of_two_signers() {
        let text = vec![b'a'; MAX_CHECKED_TEXT_LEN];
        let suffix = vector_message_suffix(Cluster::Localnet, &[u8::MAX; 32]);
        let owner = [1; 32];
        let fits = |signers: &[[u8; 32]]| -> core::result::Result<(), EnvelopeError> {
            let wire = v0_wire(&[0; 32], MessageFormat::RestrictedAscii, signers);

            SignedForm::parse(&wire)?.preamble(&owner, &[&text, suffix.as_bytes()]).map(|_| ())
        };

        assert_eq!(fits(&[owner]), Ok(()));
        assert_eq!(fits(&[owner, [2; 32]]), Ok(()));
        assert_eq!(fits(&[owner, [2; 32], [3; 32]]), Err(EnvelopeError::NotInFormat(MessageFormat::RestrictedAscii)));
    }
}
