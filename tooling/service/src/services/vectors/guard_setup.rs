//! The guard counters that a wallet lacks, which its text creates first as plain instructions. Each
//! text of a wallet runs through the guards of the scope that governs it, and a guard refuses the
//! text of a wallet without its counter. A wallet whose scope turned a guard on after it followed
//! the scope has none, and a follow needs the counters of the scope that it follows. Anyone may
//! register, and the content is fixed, so the signed text does not name them. The fee payer pays
//! their rent, so a relayed text that needs one is refused.

use intents_chain::Freshness;
use intents_check_call::vector::VectorWallet;
use intents_client::json::{base58, from_base58};
use intents_engine::{rent_exempt_minimum, RENT_SYSVAR};
use intents_planner::Instruction;
use intents_render::sol;
use intents_spec::registry::guard::GUARD_COUNTER_LEN;
use intents_spec::Address;
use serde_json::Value;

use crate::requests::plan::PlanRequest;
use crate::{ErrorCode, Service, ServiceError};

use super::known_guard::KnownGuard;
use super::refused;
use super::scope_policy::{scope_policy, ScopePolicy};

const FOLLOW_INTERFACE: &str = "solana.org/scope.follow";
/// A new counter account holds the Anchor discriminator, the reserved header and the tail's length
/// before the counter document. It holds no schedule yet.
const COUNTER_ACCOUNT_LEN: usize = 8 + 8 + 4 + GUARD_COUNTER_LEN;

/// The registrations that a text runs before its `Verify`, and the rent that they cost.
pub(super) struct GuardSetup {
    pub(super) instructions: Vec<Instruction>,
    pub(super) rent: u64,
}

impl GuardSetup {
    const NONE: Self = Self { instructions: Vec::new(), rent: 0 };

    /// The sentence that the wallet shows beside the text, or `None` without a registration.
    pub(super) fn sentence(&self) -> Option<String> {
        (!self.instructions.is_empty()).then(|| {
            format!(
                "Creates the guard counter of this wallet, which the fee payer pays once: {} SOL of rent.",
                sol(self.rent)
            )
        })
    }
}

/// The registration with each guard of the wallet's scopes whose counter it lacks: the scope that
/// governs it now, when that scope binds it, then the scope that the plan follows. The governing
/// scope's guards that the service does not know are left out, because their counters are not
/// the scope guard's.
pub(super) async fn guard_setup(
    service: &Service,
    wallet: &VectorWallet<'_>,
    plan: &PlanRequest,
    governing: &ScopePolicy,
    relay: bool,
) -> Result<GuardSetup, ServiceError> {
    let system = wallet.addresses.system;
    let followed = match followed_scope(plan)? {
        Some(scope) if scope != governing.governing => Some(scope_policy(service, scope, system).await?),
        Some(_) | None => None,
    };
    let governing_guards = match governing.binds {
        true => governing.scope_guards(),
        false => Vec::new(),
    };
    let followed_guards = followed.as_ref().map(ScopePolicy::known_guards).transpose()?.unwrap_or_default();
    let wanted =
        [(governing, governing_guards)].into_iter().chain(followed.as_ref().map(|policy| (policy, followed_guards)));

    let mut missing = Vec::new();
    for (policy, guards) in wanted {
        let counters: Vec<Address> = guards.iter().map(|guard| guard.accounts().counter).collect();
        let held = service.chain.accounts(&counters, Freshness::Uncached).await?;
        let lacking: Vec<KnownGuard> =
            guards.into_iter().zip(held).filter(|(_, held)| held.is_none()).map(|(guard, _)| guard).collect();
        missing.push((policy, lacking));
    }

    let count = missing.iter().map(|(_, lacking)| lacking.len()).sum::<usize>();
    if count == 0 {
        return Ok(GuardSetup::NONE);
    }

    let rent = counter_rent(service, count).await?;
    let payer = plan.payers.as_ref().and_then(|payers| payers.fee.as_deref()).filter(|_| !relay);
    let payer = payer.ok_or_else(|| ServiceError::refused(ErrorCode::RelayUnavailable, relay_refusal(rent)))?;
    let payer = from_base58(payer).ok_or_else(|| refused("the fee payer is a base58 address"))?;
    let instructions = missing.iter().flat_map(|(policy, lacking)| policy.registrations(lacking, payer, system));

    Ok(GuardSetup { instructions: instructions.collect(), rent })
}

fn relay_refusal(rent: u64) -> String {
    format!(
        "this wallet has no guard counter under a scope that governs it, so its texts fail until it has one; the counter costs {} SOL of rent once, which the relay does not pay; send this text with a fee payer that holds that much",
        sol(rent)
    )
}

/// The scope that the plan follows, or `None`.
fn followed_scope(plan: &PlanRequest) -> Result<Option<Address>, ServiceError> {
    let follows: Vec<&Value> = plan
        .intents
        .iter()
        .filter(|intent| intent.interface.split('@').next() == Some(FOLLOW_INTERFACE))
        .filter_map(|intent| intent.inputs.get("follows").filter(|scope| !scope.is_null()))
        .collect();
    let [follows] = follows.as_slice() else {
        return match follows.is_empty() {
            true => Ok(None),
            false => Err(refused("a text follows at most one scope")),
        };
    };

    let scope = follows.as_str().and_then(from_base58);

    scope.map(Some).ok_or_else(|| refused("the followed scope is a base58 address"))
}

async fn counter_rent(service: &Service, count: usize) -> Result<u64, ServiceError> {
    let sysvar = service.chain.account(&RENT_SYSVAR, Freshness::Live).await?;
    let sysvar = sysvar.ok_or_else(|| refused(format!("the rent sysvar {} is missing", base58(&RENT_SYSVAR))))?;
    let len = u64::try_from(COUNTER_ACCOUNT_LEN).map_err(|error| refused(error.to_string()))?;
    let each = rent_exempt_minimum(&sysvar.data, len).map_err(|error| refused(format!("{error:?}")))?;

    each.checked_mul(u64::try_from(count).map_err(|error| refused(error.to_string()))?)
        .ok_or_else(|| refused("the rent of the guard counters overflows"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new counter holds 9,365 bytes. Each schedule adds its entry later.
    #[test]
    fn a_counter_account_holds_its_header_and_the_counter_document() {
        assert_eq!(COUNTER_ACCOUNT_LEN, 9_365);
    }

    #[test]
    fn the_relay_refusal_says_what_to_do() {
        let refusal = relay_refusal(52_141_120);

        assert!(refusal.contains("costs 0.05214112 SOL of rent once"), "{refusal}");
        assert!(refusal.ends_with("send this text with a fee payer that holds that much"), "{refusal}");
    }
}
