//! A registry call of a landed transaction, read back into the intent's part of the message and the
//! interface's display. A top-level `begin_intent` holds its accounts as the verifier reads them. A
//! program that runs an intent by CPI calls `begin_inner_intent`, whose accounts start at the fee
//! payer.
//!
//! History takes the implementation's accounts from the call, because a seed or an address can read
//! state that changed after the call ran. A review derives them from the chain, because the call
//! has not run. The data that the text reads is the chain's data now.
//! A transaction that landed before `begin_intent` holds the registry's earlier calls, which
//! [`LEGACY_REGISTRY_CALLS`] names. Of those, `authorize_intent` holds the owner's signature over the text,
//! so its caller can tell whether the two agree.

use intents_engine::{Chain, Payers, Recipe, Resolution};
use intents_owner_schemes::{Ed25519, OwnerScheme, OwnerSignature};
use intents_registry_client::instruction_discriminator;
use intents_render::{Column, Name, Values};
use intents_spec::invocation::verify_args::{VerifyArgsView, INNER_SIGNED_TEXT_POLICY, SEGMENT_LAYOUT_LEN};
use intents_spec::registry::scope::Scope;
use intents_spec::wire::DocumentKind;
use intents_spec::{AccountRole, Address, Intent};

use crate::registry::{INSTRUCTIONS_SYSVAR, REGISTRY_PROGRAM};
use crate::{AccountMeta, Instruction, PlanError};

use super::decode::{account, document, full_intent, Reader};
use super::message::{part, state_recipe_accounts, witness_messages, Labeled, Rendering, Witnessed};
use super::movement::{movements, ReviewedMovement};
use super::{
    DecodedVerify, Part, RecipeAccounts, VerifyError, FEE_PAYER, IMPLEMENTATION_VERSION, INTERFACE_VERSION, RENT_PAYER,
};
use crate::stated::{stated_message, StatedMessage};
use crate::witness::decode_witnesses;

/// A call of the registry that holds an intent, decoded from its data and its accounts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandedCall<'d> {
    intent: &'d [u8],
    outputs: &'d [u8],
    bumps: &'d [u8],
    rent_cap: u64,
    check_rent_cap: u64,
    expires_at: u64,
    nested: &'d [u8],
    book: Option<Address>,
    hints: Option<Vec<u16>>,
    /// The scope that a text verifier names. Its account ends the call's accounts, after the
    /// scope guard's accounts when the scope names a guard.
    scope: Option<Address>,
    /// The instructions sysvar, then the accounts of a check, as `begin_intent` orders them.
    accounts: Vec<AccountMeta>,
    /// The accounts of the call whose labels this call takes ([`LandedCall::with_labels_of`]). One
    /// of them owns the book.
    labeling_accounts: Vec<Address>,
    pub authorization: Option<CallAuthorization<'d>>,
}

/// What a legacy `authorize_intent` adds to a check: the owner signs the intent's part, then the suffix,
/// raw or in the off-chain message that `envelope` heads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallAuthorization<'d> {
    pub owner: Address,
    pub signature: OwnerSignature<'d>,
    pub suffix: &'d [u8],
    pub envelope: &'d [u8],
}

/// The intent's part of the message, as the registry renders it, and the interface's display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedCall {
    pub text: String,
    pub display: String,
    pub guarantees: Vec<String>,
    pub kept_outputs: Vec<crate::KeptOutput>,
    pub movements: Vec<ReviewedMovement>,
}

#[derive(Debug)]
pub enum LandedCallStep {
    /// Fetch these accounts, then call [`render_landed_call`] again.
    Fetch(Vec<Address>),
    Done(Box<RenderedCall>),
}

/// A registry call that holds an intent, by what follows the check's arguments.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CallKind {
    Verify,
    /// `begin_inner_intent`, whose output policy ends the data.
    Check,
    /// A check whose data ends at the labels: a legacy check, or the check that a program holds
    /// before it adds the output policy.
    BareCheck,
    /// A legacy `authorize_intent`, whose owner's signature follows the labels.
    Authorize,
}

const CALLS: [(&str, CallKind); 2] = [("begin_intent", CallKind::Verify), ("begin_inner_intent", CallKind::Check)];

/// The registry's calls before `begin_intent`, `begin_inner_intent` and `end_intent`. No program
/// takes them now. History reads them, because the transactions that landed with them do not change.
pub const LEGACY_REGISTRY_CALLS: [&str; 5] =
    ["verify_intent", "check_intent", "check_intent_message", "check_intent_digest", "authorize_intent"];

fn call_kind(data: &[u8]) -> Option<CallKind> {
    let legacy = |name: &str| match name {
        "verify_intent" => CallKind::Verify,
        "authorize_intent" => CallKind::Authorize,
        _ => CallKind::BareCheck,
    };
    let calls = CALLS.into_iter().chain(LEGACY_REGISTRY_CALLS.into_iter().map(|name| (name, legacy(name))));

    calls.into_iter().find(|(name, _)| data.starts_with(&instruction_discriminator(name))).map(|(_, kind)| kind)
}

impl<'d> LandedCall<'d> {
    /// `None` for a call that holds no intent, such as `end_intent`. `accounts` are the call's
    /// accounts in order.
    pub fn parse(data: &'d [u8], accounts: &[Address]) -> Result<Option<Self>, VerifyError> {
        let meta = |address: &Address| AccountMeta { address: *address, role: AccountRole::Readonly };

        match call_kind(data) {
            None => Ok(None),
            Some(CallKind::Verify) => {
                let accounts: Vec<AccountMeta> = accounts.iter().map(meta).collect();

                Self::verify(data, accounts).map(Some)
            }
            Some(kind @ (CallKind::Check | CallKind::BareCheck | CallKind::Authorize)) => {
                Self::check(data, check_accounts(accounts), kind).map(Some)
            }
        }
    }

    /// The `begin_inner_intent` that a program makes from `check`, the call's data without the
    /// output policy, which the program adds.
    pub fn from_check(check: &'d [u8], accounts: &[Address]) -> Result<Self, VerifyError> {
        if !check.starts_with(&instruction_discriminator("begin_inner_intent")) {
            return Err(VerifyError::BadBeginIntent(0));
        }

        Self::check(check, check_accounts(accounts), CallKind::BareCheck)
    }

    /// The intent as the call holds it. A private intent holds its private inputs blanked.
    pub fn intent(&self) -> &'d [u8] {
        self.intent
    }

    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    pub fn check_rent_cap(&self) -> u64 {
        self.check_rent_cap
    }

    pub fn book(&self) -> Option<Address> {
        self.book
    }

    pub fn rent_payer(&self) -> Option<Address> {
        self.accounts.get(RENT_PAYER).map(|meta| meta.address)
    }

    /// The call with no hinted entry, so that its text prints no label of the book.
    pub fn without_hints(&self) -> Self {
        Self { hints: self.hints.as_ref().map(|_| Vec::new()), ..self.clone() }
    }

    /// Whether a witness of the call holds `intent`, as its own intent or as a step of its flow.
    pub fn witnesses_intent(&self, intent: &[u8]) -> bool {
        let witnesses = decode_witnesses(self.nested).map(|nested| nested.witnesses).unwrap_or_default();

        witnesses
            .iter()
            .any(|witness| witness.intent == intent || witness.steps.iter().any(|step| step.intent == intent))
    }

    /// The call with the book and the hints of `parent`, whose witness holds the call's intent. The
    /// parent's signed text printed this intent with those labels, such as a Squads transfer that a
    /// stored check runs after the proposal's execution.
    pub fn with_labels_of(&self, parent: &Self) -> Self {
        Self {
            book: parent.book,
            hints: parent.hints.clone(),
            labeling_accounts: parent.accounts.iter().map(|meta| meta.address).collect(),
            ..self.clone()
        }
    }

    /// The label that a hinted entry of the call's book in `chain` gives `address`.
    pub fn hinted_label<C: Chain>(&self, chain: &C, address: &Address) -> Option<String> {
        let book = chain.account(&self.book?).filter(|account| *account.owner == REGISTRY_PROGRAM)?;
        let labels = intents_spec::registry::labels::Labels::parse(book.data).ok()?;
        let entry = self.hints.as_ref()?.iter().find_map(|hint| labels.hinted(*hint, address))?;

        entry.label().ok().map(ToOwned::to_owned)
    }

    fn verify(data: &'d [u8], accounts: Vec<AccountMeta>) -> Result<Self, VerifyError> {
        let arguments = VerifyArgsView::parse(data).map_err(|_| VerifyError::BadBeginIntent(0))?;

        Ok(Self {
            intent: arguments.intent,
            outputs: arguments.outputs,
            bumps: arguments.bumps,
            rent_cap: arguments.layout.rent_cap_lamports(),
            check_rent_cap: 0,
            expires_at: arguments.layout.expires_at(),
            nested: arguments.nested,
            book: None,
            hints: None,
            scope: None,
            accounts,
            labeling_accounts: Vec::new(),
            authorization: None,
        })
    }

    /// The registry's check arguments, then what `kind` adds. A check states no rent cap in its
    /// text: the program's suffix states it.
    fn check(data: &'d [u8], accounts: Vec<AccountMeta>, kind: CallKind) -> Result<Self, VerifyError> {
        let bad = || VerifyError::BadBeginIntent(0);
        let mut reader = Reader(data.get(8..).ok_or_else(bad)?);
        let intent = reader.bytes().ok_or_else(bad)?;
        let outputs = reader.bytes().ok_or_else(bad)?;
        let bumps = reader.bytes().ok_or_else(bad)?;
        let _builder_bumps = reader.bytes().ok_or_else(bad)?;
        let layout = reader.take(SEGMENT_LAYOUT_LEN).ok_or_else(bad)?;
        let _chain_len = reader.array::<1>().ok_or_else(bad)?;
        let _instructions = reader.bytes().ok_or_else(bad)?;
        let nested = reader.bytes().ok_or_else(bad)?;
        let labels = match reader.array::<1>().ok_or_else(bad)? {
            [0] => CheckLabels::default(),
            [1] => CheckLabels::read(reader.bytes().ok_or_else(bad)?).ok_or_else(bad)?,
            _ => return Err(bad()),
        };
        let mut scope = None;
        let authorization = match kind {
            CallKind::Authorize => Some(authorization(core::mem::take(&mut reader.0)).ok_or_else(bad)?),
            CallKind::Check => {
                match *reader.array::<1>().ok_or_else(bad)? {
                    [policy] if policy <= 1 => {}
                    [INNER_SIGNED_TEXT_POLICY] => scope = signed_text_tail(&mut reader).ok_or_else(bad)?,
                    _ => return Err(bad()),
                }

                None
            }
            CallKind::Verify | CallKind::BareCheck => None,
        };

        if !reader.0.is_empty() {
            return Err(bad());
        }

        Ok(Self {
            intent,
            outputs,
            bumps,
            rent_cap: 0,
            check_rent_cap: layout.first_chunk::<8>().map(|bytes| u64::from_le_bytes(*bytes)).ok_or_else(bad)?,
            expires_at: layout.last_chunk::<8>().map(|bytes| u64::from_le_bytes(*bytes)).ok_or_else(bad)?,
            nested,
            book: labels.book,
            hints: labels.hints,
            scope,
            accounts,
            labeling_accounts: Vec::new(),
            authorization,
        })
    }
}

/// What a text verifier adds after the signed-text policy: the label owner, the time that the text
/// was issued at, an optional scope key, and an optional declared outflow. Returns the scope key.
fn signed_text_tail(reader: &mut Reader<'_>) -> Option<Option<Address>> {
    reader.take(32 + 8)?;
    let scope = match *reader.array::<1>()? {
        [0] => None,
        [1] => Some(Address(*reader.array::<32>()?)),
        _ => return None,
    };
    let [outflow] = *reader.array::<1>().filter(|[tag]| *tag <= 1)?;
    reader.take(usize::from(outflow) * 8)?;

    Some(scope)
}

/// The accounts that a scope adds after the witnesses' accounts: the guard's six, then the scope.
const GUARD_ACCOUNTS: usize = 6;

/// A call's accounts without the ones that its scope adds, or the scope account that the call
/// still needs to tell how many those are.
enum CheckedAccounts {
    Ready(Vec<AccountMeta>),
    Missing(Address),
}

fn without_scope_accounts<C: Chain>(call: &LandedCall<'_>, chain: &C) -> Result<CheckedAccounts, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(0);
    let Some(scope) = call.scope else { return Ok(CheckedAccounts::Ready(call.accounts.clone())) };
    let Some(account) = chain.account(&scope) else { return Ok(CheckedAccounts::Missing(scope)) };

    if *account.owner != REGISTRY_PROGRAM || call.accounts.last().map(|meta| meta.address) != Some(scope) {
        return Err(bad());
    }

    let guard = Scope::parse(account.data).and_then(|parsed| parsed.header.guard()).map_err(|_| bad())?;
    let added = if guard.is_some() { GUARD_ACCOUNTS.saturating_add(1) } else { 1 };
    let kept = call.accounts.len().checked_sub(added).ok_or_else(bad)?;

    call.accounts.get(..kept).map(|kept| CheckedAccounts::Ready(kept.to_vec())).ok_or_else(bad)
}

/// A check's accounts as `begin_intent` orders them: the instructions sysvar, then `accounts`.
fn check_accounts(accounts: &[Address]) -> Vec<AccountMeta> {
    let meta = |address: &Address| AccountMeta { address: *address, role: AccountRole::Readonly };

    core::iter::once(meta(&INSTRUCTIONS_SYSVAR)).chain(accounts.iter().map(meta)).collect()
}

/// A check's `labels`: the book, then the index of each entry that the message prints.
#[derive(Default)]
struct CheckLabels {
    book: Option<Address>,
    hints: Option<Vec<u16>>,
}

impl CheckLabels {
    fn read(bytes: &[u8]) -> Option<Self> {
        let (book, hints) = bytes.split_first_chunk::<32>()?;
        let (hints, rest) = hints.as_chunks::<2>();

        rest.is_empty().then(|| Self {
            book: Some(Address(*book)),
            hints: Some(hints.iter().map(|hint| u16::from_le_bytes(*hint)).collect()),
        })
    }
}

/// The owner, the signature, the suffix and the envelope that end an authorization. A registry
/// from before the owner kind took a 64-byte Ed25519 signature.
fn authorization(data: &[u8]) -> Option<CallAuthorization<'_>> {
    kinded_authorization(data).or_else(|| ed25519_authorization(data))
}

fn kinded_authorization(data: &[u8]) -> Option<CallAuthorization<'_>> {
    let mut reader = Reader(data);
    let owner = Address(*reader.array::<32>()?);
    let [kind] = *reader.array::<1>()?;
    let signature = OwnerSignature::new(kind, reader.bytes()?);
    let suffix = reader.bytes()?;
    let envelope = reader.bytes()?;

    reader.0.is_empty().then_some(CallAuthorization { owner, signature, suffix, envelope })
}

fn ed25519_authorization(data: &[u8]) -> Option<CallAuthorization<'_>> {
    let mut reader = Reader(data);
    let owner = Address(*reader.array::<32>()?);
    let signature = OwnerSignature::new(Ed25519::KIND, reader.array::<{ Ed25519::SIGNATURE_LEN }>()?);
    let suffix = reader.bytes()?;
    // A registry before the envelope ends the data at the suffix, and its owner signed the raw text.
    let envelope = reader.bytes().unwrap_or_default();

    reader.0.is_empty().then_some(CallAuthorization { owner, signature, suffix, envelope })
}

/// Renders `call` from `chain`, or names the accounts that it still needs.
/// `display_names` are labels that only the display prints, after the signer's own and the
/// implementation's, such as an organization list's (`DESIGN.md`, 4.5).
pub fn render_landed_call<C: Chain>(
    call: &LandedCall<'_>,
    chain: &C,
    display_names: &[Name],
) -> Result<LandedCallStep, VerifyError> {
    render_call(call, chain, Presentation::History(display_names), TextEra::Current, RecipeAccounts::Landed)
}

/// [`render_landed_call`] with the rules of a text from before `Commitment v1:`. Nothing in
/// such a text tells it from a current one, so a caller tries it when the current rules do not
/// match the owner's signature.
pub fn render_legacy_landed_call<C: Chain>(
    call: &LandedCall<'_>,
    chain: &C,
    display_names: &[Name],
) -> Result<LandedCallStep, VerifyError> {
    render_call(call, chain, Presentation::History(display_names), TextEra::Legacy, RecipeAccounts::Landed)
}

pub fn render_review_call<C: Chain>(
    call: &LandedCall<'_>,
    chain: &C,
    actor: Address,
) -> Result<LandedCallStep, VerifyError> {
    render_call(call, chain, Presentation::Owner(actor), TextEra::Current, RecipeAccounts::Derived)
}

/// The rules that a text in history was signed under.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TextEra {
    /// Today's rules, or the rules from before quotes for a text that states `Commitment v1:`.
    Current,
    /// The rules from before `Commitment v1:`.
    Legacy,
}

#[derive(Clone, Copy)]
enum Presentation<'a> {
    History(&'a [Name]),
    Owner(Address),
}

fn render_call<C: Chain>(
    call: &LandedCall<'_>,
    chain: &C,
    presentation: Presentation<'_>,
    era: TextEra,
    recipe_accounts: RecipeAccounts,
) -> Result<LandedCallStep, VerifyError> {
    let accounts = match without_scope_accounts(call, chain)? {
        CheckedAccounts::Ready(accounts) => accounts,
        CheckedAccounts::Missing(scope) => return Ok(LandedCallStep::Fetch(vec![scope])),
    };
    let instruction = Instruction { program: REGISTRY_PROGRAM, accounts, data: Vec::new() };
    let verify = DecodedVerify {
        position: 0,
        instruction: &instruction,
        intent: call.intent,
        outputs: call.outputs,
        bumps: call.bumps,
        rent_cap: call.rent_cap,
        expires_at: call.expires_at,
        flow: &[],
        nested: call.nested,
        segment: 0..1,
        built: 1..1,
        recipe_accounts,
    };
    let [fee, rent] = [FEE_PAYER, RENT_PAYER].map(|index| account(&verify, index));
    let (fee, rent) = (fee?, rent?);
    let payers = Payers { fee: &fee, rent: &rent };
    let signers: Vec<Address> =
        call.accounts.iter().map(|meta| meta.address).chain(call.labeling_accounts.iter().copied()).collect();
    let column = match (presentation, &call.authorization, era) {
        (Presentation::History(_), Some(auth), _) if intents_vector_text::has_execution_commitment(auth.suffix) => {
            Column::BareMessage
        }
        (Presentation::History(_), Some(_), TextEra::Legacy) => Column::LegacyMessage,
        _ => Column::Message,
    };
    let labeled = Labeled { book: call.book.as_ref(), signers: &signers, hints: call.hints.as_deref(), column };
    let whole = full_intent(&verify, chain, &[])?;
    let whole = whole.as_ref().map(|whole| whole.bytes.as_slice());

    match (part(&verify, whole, payers, chain, labeled)?, whole) {
        (Part::Missing(addresses), _) => Ok(LandedCallStep::Fetch(addresses)),
        (Part::Rendered(rendered), Some(whole)) => {
            let display = display(&verify, whole, payers, chain, Shown { labeled, presentation })?;
            let details = RenderedCall {
                text: rendered.part.text(),
                display: display.text,
                guarantees: display.guarantees,
                kept_outputs: display.kept_outputs,
                movements: display.movements,
            };

            Ok(LandedCallStep::Done(Box::new(details)))
        }
        (Part::Rendered(_), None) => Err(VerifyError::BadBeginIntent(0)),
    }
}

/// The interface's display, after [`part`] resolved the recipe from the same accounts.
/// The signer's labels, and the labels that only a display prints.
#[derive(Clone, Copy)]
struct Shown<'l> {
    labeled: Labeled<'l>,
    presentation: Presentation<'l>,
}

struct DisplayedCall {
    text: String,
    guarantees: Vec<String>,
    kept_outputs: Vec<crate::KeptOutput>,
    movements: Vec<ReviewedMovement>,
}

fn display<C: Chain>(
    verify: &DecodedVerify<'_>,
    whole: &[u8],
    payers: Payers<'_>,
    chain: &C,
    shown: Shown<'_>,
) -> Result<DisplayedCall, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(0);
    let intent = Intent::parse(whole).map_err(|_| bad())?;
    let document_of = |index, kind, id| {
        let address = account(verify, index)?;
        let account = chain.account(&address).ok_or_else(bad)?;

        document(&address, &account, kind, id)
    };
    let interface = document_of(INTERFACE_VERSION, DocumentKind::Interface, intent.interface())?;
    let implementation = document_of(IMPLEMENTATION_VERSION, DocumentKind::Implementation, intent.implementation())?;
    let mut recipe = Recipe::parse(interface, implementation, whole, payers).map_err(PlanError::from)?;
    state_recipe_accounts(&mut recipe, verify)?;

    if let Resolution::Missing(_) = recipe.resolve(chain).map_err(PlanError::from)? {
        return Err(bad());
    }

    let display_names = match shown.presentation {
        Presentation::History(names) => names,
        Presentation::Owner(_) => &[],
    };
    let names: Vec<Name> = Labeled { column: Column::Display, ..shown.labeled }
        .names(chain, &recipe)?
        .into_iter()
        .chain(display_names.iter().cloned())
        .collect();
    let nested = decode_witnesses(verify.nested).ok_or_else(bad)?;
    let rendering = Rendering { names: &names, column: Column::Display, outputs: &[] };
    let Witnessed::Rendered(intents) = witness_messages(verify, &nested, chain, rendering)? else { return Err(bad()) };
    let StatedMessage::Rendered(stated) = stated_message(&recipe, nested.stated_build, chain, &names, Column::Display)?
    else {
        return Err(bad());
    };
    let stated = StatedMessage::text(stated);
    let values = Values {
        outputs: verify.outputs,
        names: &names,
        intents: &intents,
        stated_intent: stated.as_deref(),
        ..Values::new(&recipe, chain)
    };
    let template = recipe.interface().display().map_err(PlanError::from)?;

    let text = values.render(template, Column::Display).map_err(PlanError::from)?;
    match shown.presentation {
        Presentation::History(_) => {
            Ok(DisplayedCall { text, guarantees: Vec::new(), kept_outputs: Vec::new(), movements: Vec::new() })
        }
        Presentation::Owner(actor) => Ok(DisplayedCall {
            text,
            guarantees: values.guarantees().map_err(PlanError::from)?,
            kept_outputs: crate::plan::kept_outputs(recipe.interface(), verify.outputs),
            movements: movements(&values, actor).map_err(PlanError::from)?,
        }),
    }
}
