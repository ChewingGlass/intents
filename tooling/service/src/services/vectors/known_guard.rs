//! The guard programs that a registration can name.

use intents_check_call::vector::GuardAccounts;
use intents_client::json::base58;

use crate::program_errors::SCOPE_GUARD;
use crate::ServiceError;

use super::refused;

/// The accounts of a wallet at the scope guard. The payer signs a registration, and an authority of
/// a scope can name any guard program, so another program could spend from the payer.
#[derive(Clone, Copy, Debug)]
pub(super) struct KnownGuard(GuardAccounts);

impl KnownGuard {
    pub(super) fn accounts(&self) -> &GuardAccounts {
        &self.0
    }
}

impl TryFrom<GuardAccounts> for KnownGuard {
    type Error = ServiceError;

    fn try_from(guard: GuardAccounts) -> Result<Self, ServiceError> {
        if guard.program != SCOPE_GUARD {
            return Err(refused(format!("the scope names the unknown guard program {}", base58(&guard.program))));
        }

        Ok(Self(guard))
    }
}
