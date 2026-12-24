use anchor_lang::prelude::*;

use crate::account::{identity, VectorAccount};
use crate::{SignatureScheme, VerifierProgram};

/// Vector's `Expand`, which the entrypoint of `program!` routes here.
pub fn expand<P: VerifierProgram>(vector: &VectorAccount<P>) -> Result<()> {
    let data = vector.data()?;
    let identity = identity::<P>(&data)?;

    P::Scheme::expand(identity.key, identity.added)
}
