//! A plan of steps of a flow (`DESIGN.md`, 4.19). Each step's `begin_intent` carries the step's
//! position and the flow's own intent, so the message can name the flow, and the signer's verifier
//! checks that the step is the one that the flow names, with the inputs that the flow binds. The
//! flow's intent holds only the inputs that the step shows, and the rest are blanked. A plan packs
//! consecutive steps, one segment each, when they fit one transaction.

use intents_engine::{blank_flow_intent, Chain, Payers, Recipe};
use intents_spec::{
    check_step_binding, Address, BindingError, Implementation, Intent, Interface, StepBinding, RECOVERY_BIT,
};

use crate::PlanError;
use intents_render::{printable, Column, Values};

/// The flow that a plan's steps belong to: the flow's interface and implementation, the flow's own
/// intent, and the position of the plan's first step, from zero.
#[derive(Clone, Copy, Debug)]
pub struct FlowStep<'a> {
    pub interface: &'a [u8],
    pub implementation: &'a [u8],
    pub intent: &'a [u8],
    pub step: u8,
    /// The plan is the recovery that the step names.
    pub recovery: bool,
}

/// What the message says of the flow: `step <i> of <n>`, or `steps <i>-<j> of <n>`, the flow's id
/// and outcome, how many steps its signer approves, which is every step, and how it recovers when it
/// stops after a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlowPart {
    pub(crate) step: u8,
    /// The position of the plan's last step, which is `step` unless the plan packs several.
    pub(crate) last: u8,
    pub(crate) recovery: bool,
    pub(crate) steps: usize,
    pub(crate) id: String,
    pub(crate) outcome: String,
    pub(crate) stops: Vec<StoppingPoint>,
}

/// A step after which the flow can stop, and the implementation that recovers it, as the flow
/// names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StoppingPoint {
    pub(crate) after: usize,
    pub(crate) recover: String,
}

impl FlowPart {
    /// The flow identity, outcome, approval count, and recovery instructions occupy separate lines.
    pub(crate) fn text(&self) -> String {
        let approvals = format!("\nApprovals: {}", self.steps);
        let stops: String = self
            .stops
            .iter()
            .map(|stop| format!("\nIf it stops after step {}: recover with {}", stop.after, stop.recover))
            .collect();

        format!("Flow: {}\n{}{approvals}{stops}", self.id, self.outcome)
    }
}

/// The flow part, or the accounts that rendering it still needs.
#[derive(Debug)]
pub(crate) enum FlowRender {
    Missing(Vec<Address>),
    Rendered(FlowPart),
}

impl<'a> FlowStep<'a> {
    /// The step `offset` places after this one, in a plan that packs consecutive steps.
    pub(crate) fn at(&self, offset: u8) -> Result<Self, PlanError> {
        let step = self.step.checked_add(offset).filter(|step| step & RECOVERY_BIT == 0);

        match (step, self.recovery && offset > 0) {
            (Some(step), false) => Ok(Self { step, ..*self }),
            _ => Err(PlanError::NotTheFlowStep(self.step)),
        }
    }

    /// `begin_intent` carries the step's position, marked when the plan is its recovery, then the
    /// flow's intent with each input that the step does not show blanked. `step_private` holds the
    /// step's own private inputs.
    pub(crate) fn data(&self, step_private: u64) -> Result<Vec<u8>, PlanError> {
        let mut intent = self.intent.to_vec();
        blank_flow_intent(
            &mut intent,
            &Interface::parse(self.interface)?,
            &Implementation::parse(self.implementation)?,
            self.step,
            self.recovery,
            step_private,
        )?;

        Ok([&[self.position()][..], &intent].concat())
    }

    /// The first byte of the flow context: the step's position, marked when the plan is its recovery.
    pub(crate) fn position(&self) -> u8 {
        if self.recovery {
            self.step | RECOVERY_BIT
        } else {
            self.step
        }
    }

    /// The flow context that `begin_intent` carries, read back.
    pub(crate) fn of_data(interface: &'a [u8], implementation: &'a [u8], data: &'a [u8]) -> Option<Self> {
        let (&position, intent) = data.split_first()?;

        Some(Self {
            interface,
            implementation,
            intent,
            step: position & !RECOVERY_BIT,
            recovery: position & RECOVERY_BIT != 0,
        })
    }

    /// The step is the flow's step at its position, with the inputs that the flow binds.
    pub(crate) fn check_binding(&self, step: &Intent<'_>, payers: Payers<'_>) -> Result<(), PlanError> {
        let binding = StepBinding {
            flow: Implementation::parse(self.implementation)?,
            flow_intent: Intent::parse(self.intent)?,
            step: intents_spec::Index::new(self.step),
            recovery: self.recovery,
            fee_payer: payers.fee,
            rent_payer: payers.rent,
            blanked: 0,
        };

        check_step_binding(&binding, step).map_err(|error| match error {
            BindingError::Spec(error) => PlanError::Spec(error),
            BindingError::NotTheStep => PlanError::NotTheFlowStep(self.step),
        })
    }

    /// Renders the flow's outcome from the flow's documents and intent, for a plan of `count` steps.
    /// `step_private` holds the private inputs of each of the plan's steps, in order. A flow input
    /// that none of them shows is blanked in every `begin_intent`, so it prints as unbound, never
    /// as the value of an intent that the signer did not check (F47).
    pub(crate) fn render<C: Chain>(
        &self,
        payers: Payers<'_>,
        chain: &C,
        step_private: &[u64],
    ) -> Result<FlowRender, PlanError> {
        let count = u8::try_from(step_private.len()).map_err(|_| PlanError::NotTheFlowStep(self.step))?;
        let last = self.at(count.saturating_sub(1))?.step;
        let recipe = Recipe::parse(self.interface, self.implementation, self.intent, payers)?;
        let shown = (0u8..).zip(step_private).try_fold(0u64, |shown, (offset, private)| {
            let position = self.step.checked_add(offset).ok_or(PlanError::NotTheFlowStep(self.step))?;

            Ok::<u64, PlanError>(
                shown
                    | recipe.implementation().shown_flow_inputs(
                        intents_spec::Index::new(position),
                        self.recovery,
                        *private,
                    )?,
            )
        })?;
        let values = Values { unbound: !shown, ..Values::new(&recipe, chain) };
        let recover_publishers = recipe
            .implementation()
            .steps()?
            .iter()
            .filter(|step| !step.recover_implementation.is_empty())
            .map(|step| step.recover_implementation.id.publisher);
        let missing: Vec<Address> = values
            .message_accounts()?
            .into_iter()
            .chain(recover_publishers)
            .filter(|address| chain.account(address).is_none())
            .collect();

        if !missing.is_empty() {
            return Ok(FlowRender::Missing(missing));
        }

        let implementation = recipe.implementation();
        let id = implementation.id();
        let steps = implementation.steps()?;
        let stops = (1usize..)
            .zip(steps)
            .filter(|(_, step)| !step.recover_implementation.is_empty())
            .map(|(after, step)| {
                let recover = &step.recover_implementation;
                let id = format!(
                    "{}/{}@^{}",
                    crate::plan::organization(values.chain, &recover.id.publisher)?,
                    printable(implementation.text(recover.name)?)?,
                    recover.id.version.major.get()
                );

                Ok(StoppingPoint { after, recover: id })
            })
            .collect::<Result<Vec<_>, PlanError>>()?;

        Ok(FlowRender::Rendered(FlowPart {
            step: self.step,
            last,
            recovery: self.recovery,
            steps: steps.len(),
            id: format!(
                "{}/{}@{}",
                crate::plan::organization(values.chain, &id.publisher)?,
                printable(implementation.name()?)?,
                id.version
            ),
            outcome: values.render(implementation.message()?, Column::Message)?,
            stops,
        }))
    }
}
