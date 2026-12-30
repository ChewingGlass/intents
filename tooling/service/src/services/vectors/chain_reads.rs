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
    let held = service.chain.account(system, Freshness::Uncached).await?;
    let balance = held.map_or(0, |account| account.lamports);

    match balance < needed {
        true => Err(refused(format!(
            "the wallet needs {} SOL for rent; add SOL to {}",
            with_decimals(needed.to_string(), Some(9)),
            base58(system)
        ))),
        false => Ok(()),
    }
}

const CLOCK_SYSVAR: Address =
    Address(solana_address::Address::from_str_const("SysvarC1ock11111111111111111111111111111111").to_bytes());

/// The Unix time of the live Clock sysvar, which the programs that check a text's window and a
/// verifier's pause read. `solana_clock::Clock` lays out `unix_timestamp` at byte 32.
pub(super) async fn chain_unix_time(service: &Service) -> Result<u64, ServiceError> {
    let clock = service.chain.account(&CLOCK_SYSVAR, Freshness::Live).await?;
    let data = clock.map(|clock| clock.data).unwrap_or_default();
    let Some(time) = data.get(32..).and_then(|bytes| bytes.first_chunk::<8>()) else {
        return Err(refused("the Clock sysvar is invalid"));
    };

    u64::try_from(i64::from_le_bytes(*time)).map_err(|_| refused("the Clock sysvar time is invalid"))
}

/// The epoch of the live Clock sysvar. `solana_clock::Clock` lays out `epoch` at byte 16.
pub(super) async fn chain_epoch(service: &Service) -> Result<u64, ServiceError> {
    let clock = service.chain.account(&CLOCK_SYSVAR, Freshness::Live).await?;
    let data = clock.map(|clock| clock.data).unwrap_or_default();
    let Some(epoch) = data.get(16..).and_then(|bytes| bytes.first_chunk::<8>()) else {
        return Err(refused("the Clock sysvar is invalid"));
    };

    Ok(u64::from_le_bytes(*epoch))
}

pub(super) async fn account(service: &Service, address: &Address) -> Result<intents_planner::Account, ServiceError> {
    find_account(service, address).await?.ok_or_else(|| refused("the on-chain account does not exist"))
}

pub(super) async fn find_account(
    service: &Service,
    address: &Address,
) -> Result<Option<intents_planner::Account>, ServiceError> {
    Ok(service.chain.account(address, Freshness::Uncached).await?)
}

/// The refusal of a Vector account that the chain does not hold. A closed account keeps its address
/// and the funds of its system wallet.
pub(super) fn not_open() -> ServiceError {
    refused("the Vector account is not open; its owner can open it at the same address and reach its funds")
}
