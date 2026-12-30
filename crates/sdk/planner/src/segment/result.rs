use intents_engine::{Chain, NoAccounts, Recipe, SignerKind};
use intents_spec::{Address, RecipeKind};

use crate::execute::{ExecuteStep, ResultTopUp, StepInputs};
use crate::plan::{checked_by_store, Built, PlannedIntent, SignerInput};
use crate::remote::{self};
use crate::verify::{Snapshot, Verification};
use crate::{Account, Instruction, PlanError, SimulationResult, Transaction};
use intents_render::{MessagePart, Name, Values};

use super::{Checking, Delivered, ObservedAccount, Segment, SegmentForm, SegmentPlanner, State};

/// What a segment's step takes from its build and its simulation.
#[derive(Clone, Copy)]
pub(super) struct StepPart<'p> {
    pub(super) built: &'p Built,
    pub(super) program_data: &'p [Address],
    pub(super) signer_inputs: &'p [SignerInput],
    pub(super) result: Option<ResultTopUp>,
}
impl<'a> SegmentPlanner<'a> {
    /// Checks the postconditions and the payer rules, then builds the step with the rent cap that
    /// the simulation measures.
    pub(super) fn checked(&mut self, checking: Checking, result: SimulationResult) -> Result<(), PlanError> {
        let snapshots = snapshots(&checking, &result)?;
        let fee = result.fee.unwrap_or(checking.estimated_fee);
        let segment_fee = fee.saturating_sub(checking.earlier_fee);
        let verification = Verification::new(
            &self.recipe,
            &checking.built.outputs,
            &snapshots,
            &checking.built.instructions,
            segment_fee,
        )?
        .with_result_top_up(checking.result.map_or(0, |result| result.lamports))
        .with_rent(checking.rent);

        verification.check(&checking.guarantees)?;
        check_provider_signers(&self.recipe, &checking.built, &snapshots)?;

        let measured = self.measured_estimates(&checking, &snapshots, segment_fee)?;
        let rent_cap = verification.rent_cap();
        let message = checking.message.clone().with_rent_cap(rent_cap);
        let step = StepPart {
            built: &checking.built,
            program_data: &checking.program_data,
            signer_inputs: &checking.signer_inputs,
            result: checking.result,
        };
        let (delivered, message) = match self.form {
            SegmentForm::BuiltOnly => (Delivered::BuiltOnly, message),
            SegmentForm::Direct => (Delivered::Direct(self.step(step, rent_cap)?), checked_by_store(message)),
            SegmentForm::Execute => (Delivered::Execute(self.step(step, rent_cap)?), message),
        };

        self.state =
            State::Planned(Box::new(Segment { measured, ..self.segment(checking, delivered, message, result)? }));

        Ok(())
    }

    /// The segment's step of `execute`. Its principals are the authority inputs that pay nothing.
    pub(super) fn step(&self, part: StepPart<'_>, rent_cap: u64) -> Result<ExecuteStep, PlanError> {
        let payers = self.recipe.payers();
        let authorities = part.signer_inputs.iter().filter(|input| input.kind == SignerKind::Authority);
        let principals = authorities.filter(|input| !payers.pays(&input.address));
        let inputs = StepInputs {
            recipe: &self.recipe,
            intent: self.documents.intent,
            chained: self.documents.chained,
            built: part.built,
            extra_accounts: &self.rounds.extra_accounts,
            rent_cap,
            nested: &self.nested,
            program_data: part.program_data,
            principals: principals.map(|input| input.address).collect(),
            result: part.result,
        };

        inputs.step()
    }

    pub(super) fn segment(
        &self,
        checking: Checking,
        delivered: Delivered,
        message: MessagePart,
        result: SimulationResult,
    ) -> Result<Segment, PlanError> {
        Ok(Segment {
            message,
            intent: PlannedIntent {
                intent: self.documents.intent.to_vec(),
                versions: self.versions()?,
                chained: self.chained.clone(),
                part: checking.message,
                message_accounts: checking.message_accounts,
                input_accounts: crate::input_accounts::input_accounts(&self.recipe)?,
                display: checking.display,
                guarantees: checking.guarantees,
                digests: self.digests,
                builder: self.builder(),
                outputs: checking.built.outputs.clone(),
                builder_simulations: self.rounds.simulations,
                verify: None,
                span: 0..0,
                built: checking.built.instructions.clone(),
                direct: None,
                labels: checking.labels,
                signer_inputs: checking.signer_inputs,
                kept_outputs: crate::plan::kept_outputs(self.recipe.interface(), &checking.built.outputs),
                measured_mints: self.measured_mints(&checking.built.outputs)?,
            },
            delivered,
            measured: Vec::new(),
            frozen: checking.built.frozen,
            built: checking.built.instructions,
            signatures: checking.signatures,
            observed: checking
                .observe
                .into_iter()
                .zip(result.accounts)
                .map(|(address, after)| ObservedAccount { address, after: after.unwrap_or_default() })
                .collect(),
            fee: result.fee.unwrap_or(checking.estimated_fee),
            units_consumed: result.units_consumed.ok_or(PlanError::NoUnits)?,
            units_by_instruction: crate::simulation::units_by_instruction(&result.logs),
            loaded_accounts_data_size: result.loaded_accounts_data_size,
        })
    }

    pub(super) fn transaction<'i>(&self, instructions: impl Iterator<Item = &'i Instruction>) -> Transaction {
        Transaction {
            priority_fee_lamports: self.priority_fee_lamports,
            ..Transaction::unbudgeted(*self.recipe.payers().fee, instructions.cloned().collect())
        }
    }

    /// The payers, each account of the implementation that resolved, the mints and organizations that the
    /// message reads, and the clock, which every simulation reads.
    pub(super) fn known_accounts(&self) -> Result<Vec<Address>, PlanError> {
        let payers = self.recipe.payers();
        let resolved = self.recipe.resolved_addresses().copied();
        let values = Values::new(&self.recipe, &NoAccounts);

        Ok([*payers.fee, *payers.rent]
            .into_iter()
            .chain(resolved)
            .chain(values.input_mints()?)
            .chain([crate::programs::CLOCK_SYSVAR])
            .chain(self.labels)
            .collect())
    }

    /// The genesis hash of the implementation's cluster.
    pub(crate) fn cluster(&self) -> &Address {
        self.recipe.implementation().cluster()
    }

    /// The implementation's names (`intents_render::Name`). They apply to the segment's message
    /// and to each nested message.
    fn versions(&self) -> Result<intents_spec::IntentVersions, PlanError> {
        let [_, _, interface, implementation] = crate::registry::fixed_accounts(&self.recipe)?;

        Ok(intents_spec::IntentVersions { interface, implementation })
    }

    pub(super) fn names<C: Chain>(&self, chain: &C) -> Result<Vec<Name>, PlanError> {
        let values = Values::new(&self.recipe, chain);

        Ok(values.own_names()?)
    }

    /// The caller or an endpoint answers this recipe while it plans.
    pub(crate) fn is_answered(&self) -> Result<bool, PlanError> {
        Ok(matches!(
            self.recipe.implementation().recipe()?,
            RecipeKind::Remote | RecipeKind::RemoteTransaction | RecipeKind::Shielded
        ))
    }

    pub(crate) fn is_shielded(&self) -> Result<bool, PlanError> {
        Ok(self.recipe.implementation().recipe()? == RecipeKind::Shielded)
    }
}
pub(super) fn snapshot_of<C: Chain>(chain: &C, address: &Address) -> Account {
    chain.account(address).map(Account::from).unwrap_or_default()
}

/// Each observed account before the simulation and after it.
/// Each account that a provider signed for is one that the implementation lists, or one that the
/// transaction creates, which holds nothing before it.
pub(super) fn check_provider_signers(
    recipe: &Recipe<'_>,
    built: &Built,
    snapshots: &[Snapshot],
) -> Result<(), PlanError> {
    if built.frozen.is_none() {
        return Ok(());
    }

    let listed = remote::implementation_signers(recipe)?;
    let created = |address: &Address| {
        snapshots.iter().any(|snapshot| {
            snapshot.address == *address && snapshot.before.lamports == 0 && snapshot.after.lamports > 0
        })
    };

    match built.signers.iter().find(|signer| !listed.contains(signer) && !created(signer)) {
        Some(signer) => Err(PlanError::ProviderSigner(*signer)),
        None => Ok(()),
    }
}

pub(super) fn snapshots(checking: &Checking, result: &SimulationResult) -> Result<Vec<Snapshot>, PlanError> {
    if let Some(error) = &result.error {
        return Err(PlanError::Simulation { error: error.clone(), logs: result.logs.clone() });
    }

    if result.accounts.len() != checking.observe.len() {
        return Err(PlanError::NoAccounts);
    }

    Ok(checking
        .observe
        .iter()
        .zip(&checking.before)
        .zip(&result.accounts)
        .map(|((address, before), after)| Snapshot {
            address: *address,
            before: before.clone(),
            after: after.clone().unwrap_or_default(),
        })
        .collect())
}
