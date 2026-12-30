use intents_engine::{Chain, Rent, RENT_SYSVAR};
use intents_spec::Address;

use crate::builder_pins::{self, PinAccounts};
use crate::execute::ExecuteStep;
use crate::execute::{scope_reads, BundleTerms, GuardInputs, ResultTopUp, PLACEHOLDER_RENT_CAP};
use crate::labels::{own_book, PlannedLabels};
use crate::nested::{NestedCall, NestedText, NestingStep, RenderedNested};
use crate::plan::{message_part, signatures, signer_inputs, Built};
use crate::remote::{self};
use crate::version_age::check_principal;
use crate::SignerInput;
use crate::{Account, FixedMessage, PlanError, Simulation, Transaction};
use intents_engine::SignerKind;
use intents_render::{Column, Name, Names, OutputValues, OwnAccounts, Values};
use intents_spec::Versioned;

use super::result::snapshot_of;
use super::{Checking, Earlier, SegmentForm, SegmentPlanner, SegmentStep, State, StepPart};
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
        if let Some(book) = earlier.terms.book.filter(|book| earlier.chain.base.account(book).is_none()) {
            self.state = State::Built(Box::new(built));
            return Ok(SegmentStep::Fetch(vec![book]));
        }

        let payers = self.recipe.payers();
        // The registry accepts only the own book of the principal that `execute` names.
        let owners: Vec<Address> = match earlier.terms.principal.or(earlier.terms.named) {
            Some(principal) => vec![principal],
            None => remote::signer_inputs(&self.recipe)?.into_iter().chain([*payers.fee, *payers.rent]).collect(),
        };
        let book = own_book(earlier.chain.base, earlier.terms.book.as_ref(), &owners)?;
        let derived = self.names(earlier.chain)?;
        let own = self.reviewed_principal(earlier).and_then(OwnAccounts::of);
        let names = Names { book, own, derived: &derived };

        let (message, display) = match (
            self.nested_text(&built.outputs, earlier.chain, names, Column::Message)?,
            self.nested_text(&built.outputs, earlier.chain, names, Column::Display)?,
        ) {
            (NestedText::Rendered(message), NestedText::Rendered(display)) => (message, display),
            (NestedText::Missing(addresses), _) | (_, NestedText::Missing(addresses)) => {
                self.state = State::Built(Box::new(built));

                return Ok(SegmentStep::Fetch(addresses));
            }
        };

        let program_data =
            match builder_pins::for_segment(&self.recipe, earlier.chain, self.delivery, earlier.terms.age)? {
                PinAccounts::Fetch(addresses) => {
                    self.state = State::Built(Box::new(built));

                    return Ok(SegmentStep::Fetch(addresses));
                }
                PinAccounts::Ready(program_data) => program_data,
            };

        // Each nested text read the version documents, so the chain holds them now.
        self.nested.iter_mut().try_for_each(|call| call.read_indexes(earlier.chain))?;
        let rendered = MessageNames { names, nested: message, nested_display: display.text };

        self.simulate_built(built, earlier, rendered, program_data)
    }

    fn nested_text<C: Chain>(
        &self,
        outputs: &[u8],
        chain: &C,
        names: Names<'_>,
        column: Column,
    ) -> Result<NestedText, PlanError> {
        let calls: Vec<Versioned<'_>> = self.nested.iter().map(NestedCall::call).collect();

        NestingStep { recipe: &self.recipe, outputs, calls: &calls }.text(chain, names, column)
    }

    fn simulate_built<C: Chain>(
        &mut self,
        built: Built,
        earlier: &Earlier<'_, C>,
        rendered: MessageNames<'_>,
        program_data: Vec<Address>,
    ) -> Result<SegmentStep, PlanError> {
        let MessageNames { names, nested, nested_display } = rendered;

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

        let chained = self.chained_texts();
        let values = Values {
            outputs: OutputValues::Stated(&built.outputs),
            nested: nested.text.as_deref(),
            names,
            chained: &chained,
            ..Values::new(&self.recipe, earlier.chain)
        };

        let own_accounts = values.message_accounts()?;
        let only_nested = nested.accounts.iter().filter(|address| !own_accounts.contains(address)).copied();
        let message_accounts: Vec<Address> = own_accounts.iter().copied().chain(only_nested).collect();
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
        let display_names: Vec<Name> = self.display_names.iter().chain(names.derived).cloned().collect();
        let shown =
            Values { nested: nested_display.as_deref(), names: Names { derived: &display_names, ..names }, ..values };
        let display = shown.render(self.recipe.interface().display()?, Column::Display)?;
        let signatures = signatures(&values, &segment, &built)?;
        let signer_inputs = signer_inputs(&values)?;
        let before: Vec<Account> = observe.iter().map(|address| snapshot_of(earlier.chain, address)).collect();

        if self.form == SegmentForm::Execute {
            GuardInputs { recipe: &self.recipe, built: &built, observed: &observe, before: &before }.check()?;
        }

        if self.form == SegmentForm::Execute {
            self.check_principals(earlier, &signer_inputs)?;
        }

        let step = StepPart { built: &built, program_data: &program_data, signer_inputs: &signer_inputs, result };
        let simulation = self.checks_simulation(step, earlier, observe.clone())?;

        let labels = PlannedLabels::of(earlier.terms.book.as_ref());
        let message_accounts = message_accounts.into_iter().chain(labels.as_ref().map(|labels| labels.book)).collect();
        let checking = Checking {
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
            rent,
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
                let execute = terms.execute(self.recipe.payers(), &steps, earlier.chain.base)?;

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

        let candidates: Vec<Address> = self.unpaid(signers).copied().chain(earlier.terms.principal).collect();

        scope_reads(earlier.chain.base, &candidates)
    }

    /// Each principal of the step but the declared one must not wait longer than the declared one.
    /// Without a declared principal, `execute` declares the first principal of its steps.
    fn check_principals<C: Chain>(&self, earlier: &Earlier<'_, C>, inputs: &[SignerInput]) -> Result<(), PlanError> {
        let payers = self.recipe.payers();
        let authorities = inputs.iter().filter(|input| input.kind == SignerKind::Authority);
        let principals: Vec<Address> =
            authorities.filter(|input| !payers.pays(&input.address)).map(|input| input.address).collect();
        let declared = earlier
            .terms
            .principal
            .or_else(|| earlier.steps.iter().find_map(ExecuteStep::first_principal))
            .or(principals.first().copied());
        let undeclared = principals.iter().filter(|principal| Some(**principal) != declared);

        undeclared
            .into_iter()
            .try_for_each(|principal| check_principal(earlier.chain.base, principal, earlier.terms.age))
    }

    /// The principal that the segment's `execute` or direct op names, when it is the reviewer, so
    /// its text prints the principal's own labels. A direct op names the declared principal. A
    /// segment that the registry does not run names none.
    fn reviewed_principal<C: Chain>(&self, earlier: &Earlier<'_, C>) -> Option<Address> {
        let named = match self.form {
            SegmentForm::Execute => earlier.terms.named,
            SegmentForm::Direct => earlier.terms.principal,
            SegmentForm::BuiltOnly => None,
        };

        named.filter(|principal| earlier.terms.reviewer == Some(*principal))
    }

    /// The step's first principal: its first authority input that pays nothing, as
    /// [`ExecuteStep::first_principal`] finds it.
    pub(crate) fn first_principal(&self) -> Result<Option<Address>, PlanError> {
        let payers = self.recipe.payers();
        let mut signers = self.recipe.present_signers()?;

        signers.try_fold(None, |found, signer| {
            let signer = signer?;
            let principal = signer.kind == SignerKind::Authority && !payers.pays(&signer.address);

            Ok(found.or(principal.then_some(signer.address)))
        })
    }

    fn unpaid<'s>(&self, signers: &'s [Address]) -> impl Iterator<Item = &'s Address> {
        let payers = self.recipe.payers();
        let [fee, rent] = [*payers.fee, *payers.rent];

        signers.iter().filter(move |signer| **signer != fee && **signer != rent)
    }
}

struct MessageNames<'n> {
    names: Names<'n>,
    nested: RenderedNested,
    nested_display: Option<String>,
}
