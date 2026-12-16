use anchor_lang::prelude::*;
use intents_vector_text::wallet::Identity;

use crate::verifier::{deployment, SignatureScheme, VECTOR_PROGRAM};

/// Vector's `Expand`, which `entrypoint.rs` routes here with the program's scheme.
pub fn expand<S: SignatureScheme>(vector: &AccountView) -> Result<()> {
    require!(vector.owned_by(&VECTOR_PROGRAM), ProgramError::InvalidAccountOwner);

    let data = vector.try_borrow()?;
    let identity = Identity::of_verifier(&data, &deployment(), S::KEY_LEN)?;

    S::expand(identity.key, identity.added)
}
