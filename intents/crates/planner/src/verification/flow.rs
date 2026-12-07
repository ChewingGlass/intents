use sdp_intents_engine::{Chain, Payers};
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{Address, Intent};

use crate::flow_step::{FlowPart, FlowRender, FlowStep};

use super::decode::{document, WholeIntent};
use super::transaction::ResolvedVerify;
use super::VerifyError;
/// The flow that a transaction is a step of, as its `verify_intent` states it.
pub(super) enum FlowResolved {
    None,
    Missing(Vec<Address>),
    Part(FlowPart),
}

struct FlowIntent<'a> {
    data: &'a [u8],
    intent: &'a WholeIntent,
}

/// Every `verify_intent` names the same flow, and they are its consecutive steps, each with the
/// inputs that the flow binds. A recovery is the transaction's only intent.
pub(super) fn resolve_flow<C: Chain>(
    resolved: &[ResolvedVerify<'_, '_>],
    payers: Payers<'_>,
    chain: &C,
    known: &[&[u8]],
) -> Result<FlowResolved, VerifyError> {
    let Some(first) = resolved.first().map(|first| first.verify) else { return Ok(FlowResolved::None) };
    let Some(intent) = first.flow.get(1..) else {
        return match resolved.iter().all(|step| step.verify.flow.is_empty()) {
            true => Ok(FlowResolved::None),
            false => Err(VerifyError::FlowsDiffer),
        };
    };

    let bad = || VerifyError::BadVerifyIntent(first.position);
    let outer = Intent::parse(intent).map_err(|_| bad())?;
    let [interface_address, implementation_address] = crate::registry::intent_versions(&outer)?;
    let (Some(interface), Some(implementation)) =
        (chain.account(&interface_address), chain.account(&implementation_address))
    else {
        return Ok(FlowResolved::Missing(vec![interface_address, implementation_address]));
    };

    let onchain = FlowStep::of_data(
        document(&interface_address, &interface, DocumentKind::Interface, outer.interface())?,
        document(&implementation_address, &implementation, DocumentKind::Implementation, outer.implementation())?,
        first.flow,
    )
    .ok_or_else(bad)?;

    let consecutive = resolved
        .iter()
        .zip(0u8..)
        .all(|(step, offset)| step.verify.flow.first().copied() == onchain.at(offset).ok().map(|step| step.position()));

    if !consecutive {
        return Err(VerifyError::FlowsDiffer);
    }

    let Some(steps) = resolved
        .iter()
        .map(|step| Some(FlowIntent { data: step.verify.flow, intent: step.intent.as_ref()? }))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(FlowResolved::None);
    };

    let blanks_to_onchain = |whole: &[u8]| {
        steps.iter().zip(0u8..).all(|(resolved, offset)| {
            let flow_step = FlowStep { intent: whole, ..onchain }.at(offset);

            flow_step.and_then(|step| step.data(resolved.intent.private_inputs)).ok().as_deref() == Some(resolved.data)
        })
    };

    let whole = known
        .iter()
        .copied()
        .find(|whole| blanks_to_onchain(whole))
        .ok_or(VerifyError::FlowIntentUnknown(first.position))?;

    let flow = FlowStep { intent: whole, ..onchain };

    let step_private = steps
        .iter()
        .zip(0u8..)
        .map(|(step, offset)| {
            let intent = Intent::parse(&step.intent.bytes).map_err(|_| bad())?;
            flow.at(offset)?.check_binding(&intent, payers)?;

            Ok(step.intent.private_inputs)
        })
        .collect::<Result<Vec<_>, VerifyError>>()?;

    Ok(match flow.render(payers, chain, &step_private)? {
        FlowRender::Missing(addresses) => FlowResolved::Missing(addresses),
        FlowRender::Rendered(part) => FlowResolved::Part(part),
    })
}
