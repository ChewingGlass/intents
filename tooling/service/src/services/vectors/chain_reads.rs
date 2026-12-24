use std::num::NonZeroU64;

use intents_chain::Freshness;
use intents_client::json::base58;
use intents_engine::Rent;
use intents_planner::with_decimals;
use intents_spec::Address;

use crate::{Service, ServiceError};

use super::refused;

/// The system wallet pays the rent and the relay fee, and keeps the rent-exempt minimum of an empty
/// account. A wallet with less fails on chain, so the owner learns it before signing.
pub(super) async fn require_rent_funds(
    service: &Service,
    system: &Address,
    rent_cap: u64,
    relay: Option<NonZeroU64>,
) -> Result<(), ServiceError> {
    if rent_cap == 0 && relay.is_none() {
        return Ok(());
    }

    let kept = Rent::HIGHEST.exempt_minimum(0).ok_or_else(|| refused("the rent minimum overflows"))?;
    let needed = [rent_cap, relay.map_or(0, NonZeroU64::get), kept]
        .into_iter()
        .try_fold(0u64, u64::checked_add)
        .ok_or_else(|| refused("the rent cap is too large"))?;
    let held = service.chain.accounts(&[*system], Freshness::Uncached).await?;
    let balance = held.into_iter().next().flatten().map_or(0, |account| account.lamports);

    match balance < needed {
        true => Err(refused(format!(
            "the wallet needs {} SOL for rent; add SOL to {}",
            with_decimals(needed.to_string(), Some(9)),
            base58(system)
        ))),
        false => Ok(()),
    }
}

/// The Unix time of the Clock sysvar, which the program that checks a text's window reads.
pub(super) async fn chain_time(service: &Service) -> Result<u64, ServiceError> {
    let bytes = clock_field(service, 32..40).await?;

    u64::try_from(i64::from_le_bytes(bytes)).map_err(|_| refused("the Clock sysvar time is invalid"))
}

/// The chain's current slot, from the Clock sysvar.
pub(super) async fn chain_slot(service: &Service) -> Result<u64, ServiceError> {
    Ok(u64::from_le_bytes(clock_field(service, 0..8).await?))
}

/// The eight bytes at `range` of the live Clock sysvar.
async fn clock_field(service: &Service, range: core::ops::Range<usize>) -> Result<[u8; 8], ServiceError> {
    let clock =
        Address(solana_address::Address::from_str_const("SysvarC1ock11111111111111111111111111111111").to_bytes());
    let accounts = service.chain.accounts(&[clock], Freshness::Live).await?;
    let bytes = accounts
        .first()
        .and_then(Option::as_ref)
        .and_then(|clock| clock.data.get(range))
        .and_then(|bytes| bytes.first_chunk::<8>())
        .ok_or_else(|| refused("the Clock sysvar is invalid"))?;

    Ok(*bytes)
}

pub(super) async fn account(service: &Service, address: &Address) -> Result<intents_planner::Account, ServiceError> {
    find_account(service, address).await?.ok_or_else(|| refused("the on-chain account does not exist"))
}

pub(super) async fn find_account(
    service: &Service,
    address: &Address,
) -> Result<Option<intents_planner::Account>, ServiceError> {
    Ok(service.chain.accounts(&[*address], Freshness::Uncached).await?.into_iter().next().flatten())
}

/// The refusal of a Vector account that the chain does not hold. A closed account keeps its address
/// and the funds of its system wallet.
pub(super) fn not_open() -> ServiceError {
    refused("the Vector account is not open; its owner can open it at the same address and reach its funds")
}
