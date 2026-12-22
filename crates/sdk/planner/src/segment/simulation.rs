use intents_engine::{Chain, Rent, RENT_SYSVAR};
use intents_spec::Address;

use crate::builder_pins::{self, PinAccounts};
use crate::execute::{scope_reads, BundleTerms, GuardInputs, ResultTopUp, PLACEHOLDER_RENT_CAP};
use crate::labels::{book_names, planned_labels};
use crate::output_intent::{OutputIntentPlanner, OutputIntentStep};
use crate::plan::{message_part, signatures, signer_inputs, Built};
use crate::remote::{self};
use crate::stated::{stated_message, StatedMessage, StatedText};
use crate::{Account, FixedMessage, PlanError, Simulation, Transaction};
use intents_render::{intent_outputs, Column, Name, Values};

use super::result::snapshot_of;
use super::{Checking, Earlier, OutputIntentPlanning, SegmentForm, SegmentPlanner, SegmentStep, State, StepPart};
impl<'a> SegmentPlanner<'a> {
    /// Renders what needs account data, then simulates the segment after the earlier segments. The
    /// fee payer and the segment's writable accounts are snapshot first, because only they can
    /// change.
    pub(super) fn simulate_segment<C: Chain>(
        &mut self,
        built: Built,
        earlier: &Earlier<'_, C>,
    ) -> Result<SegmentStep, PlanError> {
        if built.instructions.is_empty() {
            return Err(PlanError::NoInstructions);
        }

        // Every message of the segment, nested ones included, reads the signer's book.
        if let Some(book) = self.labels.filter(|book| earlier.chain.account(book).is_none()) {
            self.state = State::Built(Box::new(built));
            return Ok(SegmentStep::Fetch(vec![book]));
        }

        let expected = intent_outputs(&self.recipe, &built.outputs)?;
        let payers = self.recipe.payers();
        let signers: Vec<Address> =
            remote::signer_inputs(&self.recipe)?.into_iter().chain([*payers.fee, *payers.rent]).collect();
        let book = book_names(earlier.chain, self.labels.as_ref(), &signers)?;
        let names: Vec<Name> = book.iter().cloned().chain(self.names(earlier.chain)?).collect();

        if expected.len() != self.output_intents.len() {
            return Err(PlanError::OutputIntentCount {
                outputs: expected.len(),
                output_intents: self.output_intents.len(),
            });
        }

        if let Some((output_intent, output)) = self.output_intents.iter().zip(&expected).nth(built.output_intents.len())
        {
            let current = OutputIntentPlanner::new(output_intent, *output, names)?;

            return self.plan_output_intent(OutputIntentPlanning { built, current }, earlier);
        }

        let stated_intent =
            match stated_message(&self.recipe, self.stated_build.as_deref(), earlier.chain, &names, Column::Message)? {
                StatedMessage::Missing(addresses) => {
                    self.state = State::Built(Box::new(built));

                    return Ok(SegmentStep::Fetch(addresses));
                }
                StatedMessage::Rendered(message) => message,
            };

        let column = Column::Display;
        let stated_display =
            match stated_message(&self.recipe, self.stated_build.as_deref(), earlier.chain, &names, column)? {
                StatedMessage::Missing(addresses) => {
                    self.state = State::Built(Box::new(built));

                    return Ok(SegmentStep::Fetch(addresses));
                }
                StatedMessage::Rendered(display) => StatedMessage::text(display),
            };

        let program_data =
            match builder_pins::for_segment(&self.recipe, &built.output_intents, earlier.chain, self.delivery)? {
                PinAccounts::Fetch(addresses) => {
                    self.state = State::Built(Box::new(built));

                    return Ok(SegmentStep::Fetch(addresses));
                }
                PinAccounts::Ready(program_data) => program_data,
            };

        let rendered = MessageNames { book, names, stated_intent, stated_display };
        self.simulate_built(built, earlier, rendered, program_data)
    }

    fn simulate_built<C: Chain>(
        &mut self,
        built: Built,
        earlier: &Earlier<'_, C>,
        rendered: MessageNames,
        program_data: Vec<Address>,
    ) -> Result<SegmentStep, PlanError> {
        let MessageNames { book, names, stated_intent, stated_display } = rendered;
        let stated_publishers = stated_intent.as_ref().map(|stated| stated.publishers.clone()).unwrap_or_default();
        let stated_intent = StatedMessage::text(stated_intent);

        let fee_payer = *self.recipe.payers().fee;
        let segment = Transaction::unbudgeted(fee_payer, built.instructions.clone());
        let rent = earlier.chain.account(&RENT_SYSVAR).ok_or(PlanError::Unresolved)?;
        let rent = Rent::from_sysvar(rent.data)?;
        let result = ResultTopUp::of(&self.recipe, earlier.chain, &rent)?.filter(|_| self.form == SegmentForm::Execute);
        let changeable = segment.changeable_after(earlier.instructions);
        // The top-up moves lamports from the rent payer, so the rent cap reads its change even when
        // no built instruction names it.
        let rent_payer = *self.recipe.payers().rent;
        let unnamed_rent_payer = (result.is_some() && !changeable.contains(&rent_payer)).then_some(rent_payer);
        let observe: Vec<Address> = changeable.into_iter().chain(unnamed_rent_payer).collect();

        let intents: Vec<String> =
            built.output_intents.iter().map(|output_intent| output_intent.message.clone()).collect();
        let values = Values {
            recipe: &self.recipe,
            chain: earlier.chain,
            outputs: &built.outputs,
            intents: &intents,
            stated_intent: stated_intent.as_deref(),
            names: &names,
        };

        let message_accounts: Vec<Address> = values
            .message_accounts()?
            .into_iter()
            .chain(stated_publishers.into_iter().filter(|publisher| !values.publishers().contains(publisher)))
            .collect();
        let signer_addresses = remote::signer_inputs(&self.recipe)?;
        let scopes = self.scope_reads(earlier, &signer_addresses)?;
        let read =
            observe.iter().chain(&message_accounts).chain(&signer_addresses).chain(&scopes).chain([&RENT_SYSVAR]);
        let missing = read.fold(Vec::new(), |mut missing, address| {
            if earlier.chain.account(address).is_none() && !missing.contains(address) {
                missing.push(*address);
            }

            missing
        });

        if !missing.is_empty() {
            self.state = State::Built(Box::new(built));
            return Ok(SegmentStep::Fetch(missing));
        }

        let guarantees = values.guarantees()?;
        let message = message_part(&values, self.delivery)?;
        let output_intent_displays: Vec<String> =
            built.output_intents.iter().map(|output_intent| output_intent.display.clone()).collect();
        let display_names: Vec<Name> = book.iter().chain(self.display_names).chain(&names).cloned().collect();
        let shown = Values {
            intents: &output_intent_displays,
            stated_intent: stated_display.as_deref(),
            names: &display_names,
            ..values
        };
        let display = shown.render(self.recipe.interface().display()?, Column::Display)?;
        let signatures = signatures(&values, &segment, &built)?;
        let signer_inputs = signer_inputs(&values)?;
        let before: Vec<Account> = observe.iter().map(|address| snapshot_of(earlier.chain, address)).collect();

        if self.form == SegmentForm::Execute {
            GuardInputs { recipe: &self.recipe, built: &built, observed: &observe, before: &before }.check()?;
        }

        let step = StepPart { built: &built, program_data: &program_data, signer_inputs: &signer_inputs, result };
        let simulation = self.checks_simulation(step, earlier, observe.clone())?;

        let labels = planned_labels(self.labels.as_ref(), &book, &message.text());
        let message_accounts = message_accounts.into_iter().chain(labels.as_ref().map(|labels| labels.book)).collect();
        let checking = Checking {
            rent,
            result,
            estimated_fee: simulation.transaction.fee(),
            earlier_fee: earlier.fee,
            built,
            program_data,
            observe,
            before,
            guarantees,
            message,
            message_accounts,
            labels,
            display,
            signatures,
            signer_inputs,
        };

        self.state = State::AwaitingChecks(Box::new(checking));

        Ok(SegmentStep::Simulate(simulation))
    }

    /// The earlier steps and this one in one `execute`, or the built instructions after the earlier
    /// instructions. A provider's transaction runs as it is.
    fn checks_simulation<C: Chain>(
        &self,
        step: StepPart<'_>,
        earlier: &Earlier<'_, C>,
        observe: Vec<Address>,
    ) -> Result<Simulation, PlanError> {
        let built = step.built;
        let transaction = match (&built.frozen, self.form) {
            (Some(frozen), _) => frozen.transaction.clone(),
            (None, SegmentForm::Execute) => {
                let step = self.step(step, PLACEHOLDER_RENT_CAP)?;
                let steps: Vec<_> = earlier.steps.iter().chain([&step]).collect();
                // `execute` pays the relay fee after the steps, so the guarantees of a step never see it.
                let terms = BundleTerms { relay_fee: None, ..*earlier.terms };
                let execute = terms.execute(self.recipe.payers(), &steps, earlier.chain)?;

                self.transaction(core::iter::once(&execute))
            }
            (None, SegmentForm::BuiltOnly | SegmentForm::Direct) => {
                self.transaction(earlier.instructions.iter().chain(&built.instructions))
            }
        };

        let fixed = built
            .frozen
            .as_ref()
            .map(|frozen| FixedMessage { bytes: frozen.message.clone(), lookup_tables: frozen.lookup_tables.clone() });
        transaction.check_fit()?;

        Ok(Simulation { transaction, observe, fixed, state: earlier.state.to_vec() })
    }

    /// The own scope of each signer input that pays nothing, and of the declared principal, which
    /// `execute` reads.
    fn scope_reads<C: Chain>(&self, earlier: &Earlier<'_, C>, signers: &[Address]) -> Result<Vec<Address>, PlanError> {
        if self.form == SegmentForm::BuiltOnly {
            return Ok(Vec::new());
        }

        let payers = self.recipe.payers();
        let unpaid = signers.iter().filter(|signer| *signer != payers.fee && *signer != payers.rent);
        let candidates: Vec<Address> = unpaid.copied().chain(earlier.terms.principal).collect();

        scope_reads(earlier.chain, &candidates)
    }

    pub(super) fn plan_output_intent<C: Chain>(
        &mut self,
        mut output_intent_planning: OutputIntentPlanning<'a>,
        earlier: &Earlier<'_, C>,
    ) -> Result<SegmentStep, PlanError> {
        let step = match output_intent_planning.current.next(earlier, *self.recipe.payers().fee, self.scratch)? {
            OutputIntentStep::Fetch(addresses) => SegmentStep::Fetch(addresses),
            OutputIntentStep::Simulate(simulation) => SegmentStep::Simulate(simulation),
            OutputIntentStep::Planned(planned) => {
                output_intent_planning.built.output_intents.push(planned);

                return self.simulate_segment(output_intent_planning.built, earlier);
            }
        };

        self.state = State::OutputIntentPlanning(Box::new(output_intent_planning));

        Ok(step)
    }
}

struct MessageNames {
    book: Vec<Name>,
    names: Vec<Name>,
    stated_intent: Option<StatedText>,
    stated_display: Option<String>,
}
