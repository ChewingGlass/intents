use std::num::NonZeroU64;

use intents_chain::Freshness;
use intents_check_call::vector::{GuardAccounts, MessageAge};
use intents_client::json::base58;
use intents_planner::Instruction;
use intents_spec::registry::scope::{Enforcement, Scope};
use intents_spec::{Address, REGISTRY_PROGRAM};

use crate::{ErrorCode, Service, ServiceError};

use super::known_guard::KnownGuard;
use super::refused;

/// The settings of the scope that governs a wallet: its own scope, or the scope that it follows.
pub(super) struct ScopePolicy {
    pub(super) governing: Address,
    pub(super) maximum_age: MessageAge,
    /// Whether the own scope binds the wallet, so its texts run through the guards.
    pub(super) binds: bool,
    guards: Vec<GuardAccounts>,
}

pub(super) async fn scope_policy(
    service: &Service,
    address: Address,
    system: Address,
) -> Result<ScopePolicy, ServiceError> {
    let own = scope_account(service, &address).await?;
    let own_header = *Scope::parse(&own.data).map_err(|error| refused(error.to_string()))?.header;
    let follows = own_header.follows();
    let binds = own_header.enforcement() == Ok(Enforcement::Enforced);
    let governing = follows.unwrap_or(address);
    let account = match follows {
        Some(followed) => scope_account(service, &followed).await?,
        None => own,
    };
    let scope = Scope::parse(&account.data).map_err(|error| refused(error.to_string()))?;
    let maximum_age =
        MessageAge::try_from(scope.header.maximum_age.get()).map_err(|error| refused(error.to_string()))?;
    let guards = scope.header.guards().map_err(|error| refused(error.to_string()))?;
    let guards: Result<Vec<_>, _> =
        guards.iter().map(|guard| GuardAccounts::derive(*guard, &governing, &system)).collect();

    Ok(ScopePolicy { governing, maximum_age, binds, guards: guards.map_err(refused)? })
}

impl ScopePolicy {
    /// No guard hook runs for a direct op, so `check_direct_v1` refuses its relay fee under a guard.
    pub(super) fn check_direct_relay(&self, fee: Option<NonZeroU64>) -> Result<(), ServiceError> {
        match fee.is_some() && !self.guards.is_empty() {
            true => Err(ServiceError::refused(
                ErrorCode::RelayUnavailable,
                "the guards of the wallet's scope cannot count the relay fee of this intent, so the owner's own payer must pay the network fee; send it without the relay",
            )),
            false => Ok(()),
        }
    }

    /// The guards of the scope that are the scope guard. The others are left out.
    pub(super) fn scope_guards(&self) -> Vec<KnownGuard> {
        self.guards.iter().filter_map(|guard| KnownGuard::try_from(*guard).ok()).collect()
    }

    /// The guards of the scope, or a refusal when one of them is not the scope guard.
    pub(super) fn known_guards(&self) -> Result<Vec<KnownGuard>, ServiceError> {
        self.guards.iter().map(|guard| KnownGuard::try_from(*guard)).collect()
    }

    /// The registration of `system` with each of `guards`, which `payer` pays.
    pub(super) fn registrations(&self, guards: &[KnownGuard], payer: Address, system: Address) -> Vec<Instruction> {
        guards.iter().map(|guard| super::setup::guard_registration(payer, self.governing, system, *guard)).collect()
    }
}

/// The registry account of a scope, or the reason it is not one.
pub(super) async fn scope_account(
    service: &Service,
    address: &Address,
) -> Result<intents_planner::Account, ServiceError> {
    let account = service
        .chain
        .account(address, Freshness::Uncached)
        .await?
        .ok_or_else(|| refused(format!("the scope {} does not exist", base58(address))))?;
    if account.owner != REGISTRY_PROGRAM || Scope::parse(&account.data).is_err() {
        return Err(refused("the account is not a scope"));
    }

    Ok(account)
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::program_errors::SCOPE_GUARD;

    fn policy_of(guard_programs: &[Address]) -> ScopePolicy {
        let guard = |program: &Address| GuardAccounts {
            program: *program,
            config: Address([5; 32]),
            counter: Address([6; 32]),
        };

        ScopePolicy {
            governing: Address([4; 32]),
            maximum_age: MessageAge::DEFAULT,
            binds: true,
            guards: guard_programs.iter().map(guard).collect(),
        }
    }

    #[test]
    fn a_registration_names_the_scope_guard() {
        let (payer, system) = (Address([1; 32]), Address([2; 32]));
        let policy = policy_of(&[SCOPE_GUARD]);
        let registrations = policy.registrations(&policy.known_guards().unwrap(), payer, system);

        assert_eq!(registrations.iter().map(|built| built.program).collect::<Vec<_>>(), [SCOPE_GUARD]);
    }

    #[test]
    fn a_scope_with_another_guard_program_is_refused() {
        let hostile = Address([9; 32]);
        let refused = policy_of(&[SCOPE_GUARD, hostile]).known_guards().err().map(|error| error.message);

        assert_eq!(refused, Some(format!("the scope names the unknown guard program {}", base58(&hostile))));
    }

    #[test]
    fn a_guarded_scope_refuses_the_relay_of_a_direct_op() {
        let guard = GuardAccounts { program: Address([1; 32]), config: Address([2; 32]), counter: Address([3; 32]) };
        let policy =
            |guards| ScopePolicy { governing: Address([4; 32]), maximum_age: MessageAge::DEFAULT, binds: true, guards };
        let fee = NonZeroU64::new(5_000);
        let refused = policy(vec![guard]).check_direct_relay(fee).err();

        assert_eq!(refused.map(|error| error.code), Some(ErrorCode::RelayUnavailable));
        assert!(policy(vec![guard]).check_direct_relay(None).is_ok());
        assert!(policy(Vec::new()).check_direct_relay(fee).is_ok());
    }
}
