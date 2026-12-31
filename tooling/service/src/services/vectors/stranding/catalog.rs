//! The registry's actions as the stranding check reads them: the approved providers of each
//! interface, and whether the interface pays out of the signer's vault, read from its postconditions.

use intents_compiler::Id;
use intents_registry_client::IndexView;
use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::{BaseType, Check, Implementation, InputV1, Interface, ValueRef};

use crate::resources::{shown, NamedIndex};

use super::model::sha256;

/// An approved implementation, as the scope check sees it.
#[derive(Clone, Debug)]
pub(super) struct Provider {
    pub(super) id: Id,
    pub(super) version: SemverV1,
    pub(super) interface: Id,
    pub(super) interface_major: u16,
}

/// What an interface that pays out bounds: the SHA-256 of the input that bounds the outflow, or
/// `None` for a `closes`, which moves the whole balance.
#[derive(Clone, Debug)]
pub(super) struct Payout {
    pub(super) amount: Option<[u8; 32]>,
    /// The SHA-256 of the name of each input that can name the recipient ([`recipient_inputs`]).
    pub(super) recipients: Vec<[u8; 32]>,
    /// The SHA-256 of the name of the input that names the sender, which is the bunker's vault.
    pub(super) sender: [u8; 32],
}

#[derive(Clone, Debug)]
pub(super) struct Action {
    pub(super) id: Id,
    pub(super) payout: Option<Payout>,
    pub(super) providers: Vec<Provider>,
}

/// The input at `reference`, with its position, when the reference names an input.
fn input_at(inputs: &[InputV1], reference: ValueRef) -> Option<(usize, &InputV1)> {
    let ValueRef::Input(index) = reference else { return None };
    let position = usize::from(u8::from(index));

    inputs.get(position).map(|input| (position, input))
}

fn base_of(input: &InputV1) -> Option<BaseType> {
    input.value_type().ok().filter(|value_type| !value_type.array).map(|value_type| value_type.base)
}

/// The sender, the token and the bound of an `outflow`, or of a `closes` without a bound.
fn outflow_of(check: &Check<ValueRef, ValueRef>) -> Option<(ValueRef, ValueRef, Option<ValueRef>)> {
    match *check {
        Check::Outflow { from, mint, max } => Some((from, mint, Some(max))),
        Check::Closes { from, mint } => Some((from, mint, None)),
        Check::Inflow { .. }
        | Check::NoOtherOutflows { .. }
        | Check::InvokesOnly { .. }
        | Check::Delegates { .. }
        | Check::NoDelegate { .. } => None,
    }
}

/// The inputs that can name the recipient of an outflow of `mint` from the input at `sender`: the
/// owner of each `inflow` of the same mint, or, without one, every address input that is neither a
/// signer nor the sender. A limit on any of them counts as a limit on the recipient, so a stranding
/// is never missed. The wallet reads the same rule (`apps/wallet/src/model/payouts.ts`).
fn recipient_inputs(
    inputs: &[InputV1],
    checks: &[Check<ValueRef, ValueRef>],
    sender: usize,
    mint: ValueRef,
) -> Vec<usize> {
    let inflows: Vec<usize> = checks
        .iter()
        .filter_map(Check::inflow)
        .filter(|movement| movement.mint == mint)
        .filter_map(|movement| input_at(inputs, movement.owner).map(|(position, _)| position))
        .filter(|position| *position != sender)
        .collect();
    if !inflows.is_empty() {
        return inflows;
    }

    let candidate = |(position, input): &(usize, &InputV1)| {
        *position != sender && !input.signer() && base_of(input) == Some(BaseType::Address)
    };

    inputs.iter().enumerate().filter(candidate).map(|(position, _)| position).collect()
}

/// The payout of an interface document: an `outflow` or a `closes` takes a token that an input
/// chooses from a signer, no `inflow` returns value to that signer, and another address input names
/// the recipient.
pub(super) fn payout_of(document: &[u8]) -> Option<Payout> {
    let interface = Interface::parse(document).ok()?;
    let inputs = interface.inputs().ok()?;
    let checks: Vec<Check<ValueRef, ValueRef>> =
        interface.post_conditions().ok()?.iter().filter_map(|condition| condition.decode().ok()).collect();
    let returns_to: Vec<usize> = checks
        .iter()
        .filter_map(Check::inflow)
        .filter_map(|movement| input_at(inputs, movement.owner).map(|(position, _)| position))
        .collect();

    let (sender, mint, bound) = checks.iter().filter_map(outflow_of).find_map(|(from, mint, max)| {
        let (sender, signer) = input_at(inputs, from)?;
        let (_, token) = input_at(inputs, mint)?;
        let pays = signer.signer()
            && base_of(signer) == Some(BaseType::Address)
            && base_of(token) == Some(BaseType::Mint)
            && !returns_to.contains(&sender);

        pays.then_some((sender, mint, max))
    })?;
    let name_hash =
        |position: usize| inputs.get(position).and_then(|input| interface.text(input.name).ok()).map(sha256);
    let recipients: Vec<[u8; 32]> =
        recipient_inputs(inputs, &checks, sender, mint).into_iter().filter_map(name_hash).collect();
    let amount =
        bound.and_then(|max| input_at(inputs, max)).and_then(|(_, input)| interface.text(input.name).ok()).map(sha256);
    let sender = name_hash(sender)?;

    (!interface.is_read() && !recipients.is_empty()).then_some(Payout { amount, recipients, sender })
}

/// The provider of an implementation index, when its interface approves it and it is not paused or
/// deprecated.
fn provider_of(index: &NamedIndex, interface: &NamedIndex, interface_view: &IndexView<'_>) -> Option<Provider> {
    let view = IndexView::parse(&index.data).ok()?;
    let listed = view.kind() == Ok(DocumentKind::Implementation)
        && view.interface() == &interface.address
        && interface_view.approves(&index.address)
        && !view.paused()
        && view.deprecation().is_none();
    let document = index.document.as_deref().filter(|_| listed)?;
    let implementation = Implementation::parse(document).ok()?;

    Some(Provider {
        id: index.id.clone()?,
        version: shown(&view)?.version,
        interface: interface.id.clone()?,
        interface_major: implementation.implements().version.major.get(),
    })
}

/// Each interface of the listing that has an approved provider.
pub(super) fn actions_of(indexes: &[NamedIndex]) -> Vec<Action> {
    indexes
        .iter()
        .filter_map(|interface| {
            let view = IndexView::parse(&interface.data).ok()?;
            let providers: Vec<Provider> =
                indexes.iter().filter_map(|index| provider_of(index, interface, &view)).collect();
            let listed = view.kind() == Ok(DocumentKind::Interface) && !providers.is_empty();

            listed.then_some(Action {
                id: interface.id.clone()?,
                payout: interface.document.as_deref().and_then(payout_of),
                providers,
            })
        })
        .collect()
}
