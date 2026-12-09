//! The owner's change of the vault's scope: entries to add and remove, and the mode after. The
//! service checks the change against the stored scope before the owner signs, and the bunker checks
//! it again onchain. With relay execution, Kora sponsors the transaction fee. The vault pays the
//! rent of the entries that the change adds.

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{self, MessageAge, MessageWindow, ScopeChange, ScopeMode, ScopeRule, StoredScope};
use sdp_intents_spec::Address;
use serde_json::{json, Value};

use super::bunker::{identity, Identity};
use super::signed::{invalid, owner_signature, payer, SignedCall};
use super::Execution;
use crate::owner_signature::SignedText;
use crate::requests::wallets::{ScopeAuthorization, ScopeModeName, ScopeRequest};
use crate::{Service, ServiceError};

/// `SysvarRent111111111111111111111111111111111`, which prices the account's change of size.
const RENT_SYSVAR: Address = Address([
    6, 167, 213, 23, 25, 44, 92, 81, 33, 140, 201, 76, 61, 74, 241, 127, 88, 218, 238, 8, 155, 161, 253, 68, 227, 219,
    217, 138, 0, 0, 0, 0,
]);

pub(crate) async fn handle(service: &Service, vault: &str, body: ScopeRequest) -> Result<Value, ServiceError> {
    let identity = identity(service, vault).await?;
    let now = crate::bunker::now(service).await?;
    let (authorization, signature) = match body {
        ScopeRequest::Prepare { add, remove, mode, execution, payers } => {
            // The text starts early, as an intent's does, and lives `duration` from its start.
            let duration = u64::from(identity.maximum.seconds().min(MessageAge::DEFAULT.seconds()));
            let issued_at = now.saturating_sub(bunker::CLOCK_SKEW_SECONDS.min(duration / 2));
            let expires_at = issued_at.checked_add(duration).ok_or_else(|| invalid("invalid expiry"))?;
            let nonce = identity.nonces.epoch_nonce().text();

            (ScopeAuthorization { add, remove, mode, issued_at, expires_at, nonce, execution, payers }, None)
        }
        ScopeRequest::Submit { authorization, signature, signed_form } => {
            (authorization, Some(SignedText::read(&signature, signed_form.as_ref())?))
        }
    };

    if authorization.nonce != identity.nonces.epoch_nonce().text() {
        return Err(invalid("the wallet nonce changed; prepare the scope change again"));
    }

    let window = MessageWindow::new(authorization.issued_at, authorization.expires_at, now, identity.maximum)
        .map_err(|_| invalid("the scope authorization is outside the wallet's message lifetime"))?;
    let (add, remove) = (rules(&authorization.add)?, rules(&authorization.remove)?);
    let mode = mode_of(authorization.mode);
    let stored = StoredScope::parse(&identity.state).ok_or_else(|| invalid("the bunker's scope does not parse"))?;
    check_change(&stored, &add, &remove, mode)?;

    let rent = service.chain.accounts(&[RENT_SYSVAR], Freshness::Live).await?;
    let rent_sysvar = rent.first().and_then(Option::as_ref).ok_or_else(|| invalid("the cluster has no Rent sysvar"))?;
    let change = ScopeChange {
        owner: &identity.owner,
        owner_kind: identity.owner_key.kind(),
        nonce: identity.nonces.epoch_nonce(),
        cluster: &service.cluster,
        window,
        add: &add,
        remove: &remove,
        mode,
        entries: stored.entries.len(),
        rent_sysvar: &rent_sysvar.data,
    };
    let call = bunker::scope_call(&change).map_err(invalid)?;
    let payer = payer(service, authorization.execution, authorization.payers.as_ref())?;
    let Some(signature) = signature else {
        return Ok(json!({ "kind": "sign", "text": call.text, "authorization": authorization }));
    };

    submit(service, &identity, &call, authorization.execution, payer, &signature).await
}

fn rules(names: &[String]) -> Result<Vec<ScopeRule<'_>>, ServiceError> {
    names.iter().map(|name| ScopeRule::parse(name).map_err(|_| invalid(format!("{name} is no scope rule")))).collect()
}

/// The changes that the bunker refuses onchain, refused before the owner signs.
fn check_change(
    stored: &StoredScope<'_>,
    add: &[ScopeRule<'_>],
    remove: &[ScopeRule<'_>],
    mode: ScopeMode,
) -> Result<(), ServiceError> {
    let allowed = stored.mode.may_become(mode)
        && (add.is_empty() || stored.mode.may_add())
        && (remove.is_empty() || stored.mode.may_remove());
    if !allowed {
        return Err(invalid("the scope's mode does not allow this change"));
    }

    if add.is_empty() && remove.is_empty() && mode == stored.mode {
        return Err(invalid("the scope change changes nothing"));
    }

    let held =
        |rule: &ScopeRule<'_>| stored.entries.iter().any(|entry| entry.name() == Some(rule.to_string().as_str()));
    if let Some(rule) = add.iter().find(|rule| held(rule)) {
        return Err(invalid(format!("the scope already holds {rule}")));
    }

    match remove.iter().find(|rule| !held(rule)) {
        Some(rule) => Err(invalid(format!("the scope does not hold {rule}"))),
        None => Ok(()),
    }
}

pub(crate) fn mode_of(name: ScopeModeName) -> ScopeMode {
    match name {
        ScopeModeName::Open => ScopeMode::Open,
        ScopeModeName::Scoped => ScopeMode::Scoped,
        ScopeModeName::NarrowOnly => ScopeMode::NarrowOnly,
        ScopeModeName::Frozen => ScopeMode::Frozen,
    }
}

async fn submit(
    service: &Service,
    identity: &Identity,
    call: &bunker::BunkerCall,
    execution: Execution,
    payer: Address,
    signature: &SignedText,
) -> Result<Value, ServiceError> {
    let signature = owner_signature(call, &identity.owner_key, signature, "scope change")?;
    let signed = SignedCall::compile(service, call, &signature, &payer, execution).await?;
    match execution {
        Execution::Relay { .. } => {
            let addresses = bunker::addresses(&identity.owner).map_err(invalid)?;
            let written = vec![addresses.bunker, addresses.vault];
            let signature = crate::kora::submit_owner_call(service, &signed.message, call, &signature, written).await?;

            Ok(json!({ "kind": "done", "signature": signature, "transaction": null }))
        }
        Execution::Wallet => Ok(signed.for_wallet()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_rent_sysvar_address_is_the_sysvar() {
        let sysvar = solana_address::Address::from_str_const("SysvarRent111111111111111111111111111111111");

        assert_eq!(super::RENT_SYSVAR.0, sysvar.to_bytes());
    }
}
