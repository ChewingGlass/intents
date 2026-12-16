use anchor_lang::prelude::*;
use intents_vector_text::wallet::Identity;

use crate::{SignatureScheme, VerifierProgram};

/// Vector's `Expand`, which the entrypoint of `program!` routes here.
pub fn expand<P: VerifierProgram>(vector: &AccountView) -> Result<()> {
    require!(vector.owned_by(&P::VECTOR_PROGRAM), ProgramError::InvalidAccountOwner);

    let data = vector.try_borrow()?;
    let identity = Identity::of_verifier(&data, &P::DEPLOYMENT, P::Scheme::KEY_LEN)?;

    P::Scheme::expand(identity.key, identity.added)
}
