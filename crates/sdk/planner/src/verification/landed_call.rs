//! The steps of a registry `execute` in a landed transaction, read back into each intent's part of
//! the message and the interface's display.
//!
//! History takes the implementation's accounts from the call, because a seed or an address can read
//! state that changed after the call ran. A review derives them from the chain, because the call
//! has not run. The data that the text reads is the chain's data now.

use intents_engine::{Chain, Payers, Recipe, Resolution};
use intents_render::{Column, Name, Values};
use intents_spec::invocation::execute_args::{ExecuteArgsView, LabelHintsView, StepView};
use intents_spec::wire::DocumentKind;
use intents_spec::{AccountRole, Address, Intent, EXECUTE};

use crate::registry::REGISTRY_PROGRAM;
use crate::{AccountMeta, PlanError};

use super::decode::{account, decode_execute, decode_step, document, full_intent, StepPayers};
use super::message::{output_intent_messages, part, state_recipe_accounts, Labeled, OutputIntentTexts, Rendering};
use super::movement::{movements, ReviewedMovement};
use super::{
    DecodedVerify, Part, RecipeAccounts, VerifyError, FEE_PAYER, IMPLEMENTATION_VERSION, INTERFACE_VERSION, RENT_PAYER,
};
use crate::stated::{stated_message, StatedMessage};

/// One step of a landed `execute`, with the labels that the call holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandedCall<'d> {
    step: DecodedVerify<'d>,
    book: Option<Address>,
    hints: Option<Vec<u16>>,
    /// The accounts of the call whose labels this call takes ([`LandedCall::with_labels_of`]). One
    /// of them owns the book.
    labeling_accounts: Vec<Address>,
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

impl<'d> LandedCall<'d> {
    /// Each step of a call of `execute`, or none for another call. `accounts` are the call's
    /// accounts in order.
    pub fn parse(data: &'d [u8], accounts: &[Address]) -> Result<Vec<Self>, VerifyError> {
        if !data.starts_with(&EXECUTE) {
            return Ok(Vec::new());
        }

        let args = data.get(EXECUTE.len()..).map(ExecuteArgsView::parse);
        let labels = args.and_then(Result::ok).ok_or(VerifyError::BadBeginIntent(0))?.labels;

        Ok(decode_execute(0, data, &readonly(accounts))?.into_iter().map(|step| Self::labeled(step, labels)).collect())
    }

    /// The step of a direct op, which `check_direct_v1` builds with `authority` as both payers. Its
    /// accounts are positions in `remaining`.
    pub fn direct(
        step: StepView<'d>,
        expires_at: u64,
        authority: Address,
        remaining: &[Address],
        labels: Option<LabelHintsView<'d>>,
    ) -> Result<Self, VerifyError> {
        let authority = AccountMeta { address: authority, role: AccountRole::Readonly };
        let payers = StepPayers { fee: authority, rent: authority };

        Ok(Self::labeled(decode_step(0, step, expires_at, payers, &readonly(remaining))?, labels))
    }

    fn labeled(step: DecodedVerify<'d>, labels: Option<LabelHintsView<'_>>) -> Self {
        Self {
            step: DecodedVerify { recipe_accounts: RecipeAccounts::Landed, ..step },
            book: labels.map(|labels| labels.book),
            hints: labels.map(|labels| labels.entries.iter().map(|entry| entry.get()).collect()),
            labeling_accounts: Vec::new(),
        }
    }

    /// The intent as the call holds it. A private intent holds its private inputs blanked.
    pub fn intent(&self) -> &'d [u8] {
        self.step.intent
    }

    pub fn expires_at(&self) -> u64 {
        self.step.expires_at
    }

    pub fn rent_cap(&self) -> u64 {
        self.step.rent_cap
    }

    pub fn book(&self) -> Option<Address> {
        self.book
    }

    pub fn rent_payer(&self) -> Option<Address> {
        self.step.accounts.get(RENT_PAYER).map(|meta| meta.address)
    }

    /// The call whose part states no rent cap. A Vector text states the rent in its own `Rent:`
    /// line, which names the payer.
    pub fn without_rent(&self) -> Self {
        Self { step: DecodedVerify { rent_cap: 0, ..self.step.clone() }, ..self.clone() }
    }

    /// The call with no hinted entry, so that its text prints no label of the book.
    pub fn without_hints(&self) -> Self {
        Self { hints: self.hints.as_ref().map(|_| Vec::new()), ..self.clone() }
    }

    /// Whether an output intent of the call holds `intent`.
    pub fn output_intents_intent(&self, intent: &[u8]) -> bool {
        self.step.nested.output_intents.iter().any(|output_intent| output_intent.intent == intent)
    }

    /// The call with the book and the hints of `parent`, whose output intent holds the call's intent. The
    /// parent's signed text printed this intent with those labels, such as a Squads transfer that a
    /// stored check runs after the proposal's execution.
    pub fn with_labels_of(&self, parent: &Self) -> Self {
        Self {
            book: parent.book,
            hints: parent.hints.clone(),
            labeling_accounts: parent.step.accounts.iter().map(|meta| meta.address).collect(),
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
}

fn readonly(accounts: &[Address]) -> Vec<AccountMeta> {
    accounts.iter().map(|address| AccountMeta { address: *address, role: AccountRole::Readonly }).collect()
}

/// Renders `call` from `chain`, or names the accounts that it still needs.
/// `display_names` are labels that only the display prints, after the signer's own and the
/// implementation's, such as an organization list's (`DESIGN.md`, 4.5).
pub fn render_landed_call<C: Chain>(
    call: &LandedCall<'_>,
    chain: &C,
    display_names: &[Name],
) -> Result<LandedCallStep, VerifyError> {
    render_call(call, chain, Presentation::History(display_names))
}

/// Renders a step that has not run, for `actor`, with the implementation's accounts from the chain.
pub fn render_review_call<C: Chain>(
    call: &LandedCall<'_>,
    chain: &C,
    actor: Address,
) -> Result<LandedCallStep, VerifyError> {
    let derived = LandedCall {
        step: DecodedVerify { recipe_accounts: RecipeAccounts::Derived, ..call.step.clone() },
        ..call.clone()
    };

    render_call(&derived, chain, Presentation::Owner(actor))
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
) -> Result<LandedCallStep, VerifyError> {
    let verify = &call.step;
    let [fee, rent] = [FEE_PAYER, RENT_PAYER].map(|index| account(verify, index));
    let (fee, rent) = (fee?, rent?);
    let payers = Payers { fee: &fee, rent: &rent };
    let signers: Vec<Address> =
        verify.accounts.iter().map(|meta| meta.address).chain(call.labeling_accounts.iter().copied()).collect();
    let labeled =
        Labeled { book: call.book.as_ref(), signers: &signers, hints: call.hints.as_deref(), column: Column::Message };
    let whole = full_intent(verify, chain, &[])?;
    let whole = whole.as_deref();

    match (part(verify, whole, payers, chain, labeled)?, whole) {
        (Part::Missing(addresses), _) => Ok(LandedCallStep::Fetch(addresses)),
        (Part::Rendered(rendered), Some(whole)) => {
            let display = display(verify, whole, payers, chain, Shown { labeled, presentation })?;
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
    let nested = &verify.nested;
    let rendering = Rendering { names: &names, column: Column::Display, outputs: &[] };
    let OutputIntentTexts::Rendered(intents) = output_intent_messages(verify, nested, chain, rendering)? else {
        return Err(bad());
    };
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
