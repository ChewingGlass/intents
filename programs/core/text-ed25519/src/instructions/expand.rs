use anchor_lang::prelude::*;
use intents_vector_text::wallet::Identity;

use crate::{deployment, scheme, VECTOR_PROGRAM};

/// Vector's `Expand`, which `entrypoint.rs` routes here. An Ed25519 identity is complete as created.
pub fn expand(vector: &AccountView) -> Result<()> {
    require!(vector.owned_by(&VECTOR_PROGRAM), ProgramError::InvalidAccountOwner);

    let data = vector.try_borrow()?;
    let identity = Identity::of_verifier(&data, &deployment(), scheme::KEY_LEN)?;

    scheme::expand(identity.key, identity.added)
}
