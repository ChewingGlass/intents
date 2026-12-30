//! The plan of one or more intents. Each intent is one segment of the transaction, planned in
//! order, so each segment's simulations run the earlier segments first. Under registry delivery the
//! steps of every segment share one `execute`. The last simulation is the whole transaction, and
//! its compute units set the budget. Its heap frame is the smallest one in which every simulation
//! ran (`heap.rs`).

use std::num::NonZeroU64;

use intents_engine::{Chain, Payers, RENT_SYSVAR};
use intents_spec::wire::MeasuredOutputs;
use intents_spec::{Address, Index};

use crate::accounts::Overlay;
use intents_render::MessagePart;

use crate::execute::{named_principal, BundleTerms, ExecuteStep};
use crate::heap::HeapFrame;
use crate::plan::{plan_message, MessageHeader, PlannedIntent};
use crate::programs::{clock_unix_seconds, CLOCK_SYSVAR};
use crate::projection::{Projected, Projection};
use crate::segment::{
    Delivered, Earlier, MeasuredEstimate, Segment, SegmentForm, SegmentPlace, SegmentPlanner, SegmentStep,
};
use crate::unmet::explained;
use crate::version_age::{governing_minimum, limited_book, LimitedBook, ScopeRead, VersionAge};
use crate::{
    AccountMap, Budget, Estimates, Instruction, IntentDocuments, Plan, PlanError, RequiredSignature, Simulation,
};
use intents_compiler::Delivery;
use intents_registry_client::own_scope_address;

/// What `prepare` plans: one or more intents, and the payers and priority fee of the transaction.
#[derive(Clone, Debug)]
pub struct PlanRequest<'a> {
    pub intents: Vec<IntentDocuments<'a>>,
    pub payers: Payers<'a>,
    pub priority_fee_lamports: u64,
    /// How long after the planner reads the clock the transaction can still land.
    pub valid_for_seconds: u64,
    /// The Clock time after which the transaction cannot land. When it is set, it replaces the
    /// clock plus `valid_for_seconds`, so the steps of one signed text share one expiry.
    pub expires_at: Option<u64>,
    /// The book that `execute` names, whose labels each intent's message prints. Without one, the
    /// declared principal's own book when its scope limits an input to that book.
    pub labels: Option<Address>,
    /// Labels that only the display prints, such as the entries of the organization lists that the
    /// person chose. No message prints them (`DESIGN.md`, 4.5).
    pub display_names: &'a [intents_render::Name],
    pub delivery: Delivery,
    /// The account whose scope governs the `execute`. Without one, the first step's first authority
    /// input that pays nothing.
    pub principal: Option<Address>,
    /// The account that the person signs as. The texts print the own labels of the principal only
    /// when it is this account, as the signer's verifier renders them. A service takes it from the
    /// request, so it only selects which text the planner renders.
    pub reviewer: Option<Address>,
    /// The start of the signed text's validity window, which `execute` carries for a check.
    pub issued_at: u64,
    /// Lamports from the principal to the fee payer, which `execute` carries.
    pub relay_fee: Option<NonZeroU64>,
    /// An empty store, where the planner keeps each chained intent at its estimate.
    pub estimates: &'a Estimates,
}
use crate::{FrozenTransaction, RemoteAnswer, RemoteCall, ShieldedCall, SimulationResult, Transaction};

impl PlanRequest<'_> {
    /// The measured outputs of the intent at `position` that a later intent reads.
    fn read_outputs(&self, position: usize) -> Vec<Index<MeasuredOutputs>> {
        let references = self.intents.iter().flat_map(|intent| intent.chained);

        references
            .filter(|reference| usize::from(reference.step) == position)
            .map(|reference| reference.output)
            .collect()
    }
}

/// What the caller does next for the planner.
#[derive(Debug)]
pub enum Step {
    /// Fetch these accounts, such as with one `getMultipleAccounts`, then call `next` again.
    Fetch(Vec<Address>),
    /// Simulate this transaction and pass the result to `simulated`, then call `next` again.
    Simulate(Simulation),
    /// Call a remote recipe's endpoint and pass its answer to `called`, then call `next` again.
    Call(RemoteCall),
    /// Build and prove a shielded spend, and pass its unsigned transaction to `called` as a
    /// provider's transaction, then call `next` again.
    Shield(ShieldedCall),
    Done(Box<Plan>),
}

/// `prepare` with no IO. Each `next` returns the fetch or the simulation that the plan needs, and
/// the caller answers it.
pub struct Planner<'a> {
    segments: Vec<SegmentPlanner<'a>>,
    payers: Payers<'a>,
    priority_fee_lamports: u64,
    /// The genesis hash of the cluster that every implementation of the plan is for.
    cluster: Address,
    valid_for_seconds: u64,
    fixed_expires_at: Option<u64>,
    /// The terms of `execute`. Its expiry is set once the clock is read.
    terms: BundleTerms,
    clock_read: bool,
    /// The declared principal's minimum version age is read once, after the clock.
    age_read: bool,
    /// Without a requested book, the declared principal's limits choose it once, after the clock.
    book_read: bool,

    intents: Vec<PlannedIntent>,
    messages: Vec<MessagePart>,
    /// The built instructions that run at the top level.
    built: Vec<Instruction>,
    /// The steps that one `execute` runs after `built`.
    steps: Vec<ExecuteStep>,
    direct: Option<ExecuteStep>,
    signatures: Vec<RequiredSignature>,
    after: AccountMap,
    /// For each planned segment, the outputs that a later segment reads.
    measured: Vec<Vec<MeasuredEstimate>>,
    last: Option<Measured>,
    frozen: Option<FrozenTransaction>,
    projection: Option<Projection>,
    projected: Vec<(Address, crate::Account)>,

    heap: HeapFrame,
    /// The simulation that `next` asked for last. `retry` holds it again when it ran out of heap,
    /// and `next` asks for it in the larger frame.
    asked: Option<Simulation>,
    retry: Option<Simulation>,
}

/// The simulation of the transaction up to the end of the last planned segment.
#[derive(Clone)]
struct Measured {
    fee: u64,
    units_consumed: u64,
    units_by_instruction: Vec<Option<u64>>,
    loaded_accounts_data_size: Option<u32>,
}

impl<'a> Planner<'a> {
    /// `scratch` is any address that holds no account, where a builder simulation writes its result.
    /// A fresh random address keeps others from creating an account there first.
    pub fn new(request: &PlanRequest<'a>, scratch: Address) -> Result<Self, PlanError> {
        let segments = request
            .intents
            .iter()
            .zip(0usize..)
            .map(|(documents, position)| {
                let place = SegmentPlace {
                    scratch,
                    display_names: request.display_names,
                    delivery: request.delivery,
                    estimates: request.estimates,
                    read_outputs: request.read_outputs(position),
                };

                SegmentPlanner::new(*documents, request.payers, request.priority_fee_lamports, place)
                    .map_err(|error| explained(error, documents.implementation))
            })
            .collect::<Result<Vec<_>, _>>()?;

        let cluster = *segments.first().ok_or(PlanError::NoIntents)?.cluster();

        if segments.iter().any(|segment| *segment.cluster() != cluster) {
            return Err(PlanError::ClustersDiffer);
        }

        // The caller answers a shielded spend with one `built`, which no other answered intent can share.
        let answered = segments.iter().map(SegmentPlanner::is_answered).collect::<Result<Vec<_>, _>>()?;
        let shielded = segments.iter().map(SegmentPlanner::is_shielded).collect::<Result<Vec<_>, _>>()?;

        if shielded.contains(&true) && answered.iter().filter(|answered| **answered).count() > 1 {
            return Err(PlanError::ShieldedNotAlone);
        }

        if segments.len() > 1 && segments.iter().any(|segment| segment.form == SegmentForm::Direct) {
            return Err(PlanError::DirectNotAlone);
        }

        let executed = segments.iter().filter(|segment| segment.form == SegmentForm::Execute);
        let step_principals = executed.map(SegmentPlanner::first_principal).collect::<Result<Vec<_>, _>>()?;
        let terms = BundleTerms {
            expires_at: 0,
            issued_at: request.issued_at,
            principal: request.principal,
            relay_fee: request.relay_fee,
            age: VersionAge::NONE,
            book: request.labels,
            named: named_principal(request.principal, step_principals.into_iter()),
            reviewer: request.reviewer,
        };

        Ok(Self {
            payers: request.payers,
            cluster,
            priority_fee_lamports: request.priority_fee_lamports,
            valid_for_seconds: request.valid_for_seconds,
            fixed_expires_at: request.expires_at,
            terms,
            clock_read: false,
            age_read: request.principal.is_none(),
            book_read: request.principal.is_none() || request.labels.is_some(),
            segments,
            intents: Vec::new(),
            messages: Vec::new(),
            built: Vec::new(),
            steps: Vec::new(),
            direct: None,
            signatures: Vec::new(),
            after: AccountMap::default(),
            measured: Vec::new(),
            last: None,
            frozen: None,
            projection: None,
            projected: Vec::new(),
            heap: HeapFrame::Default,
            asked: None,
            retry: None,
        })
    }

    /// Plans the intents to run after a spend in one program instruction, as a ring program runs
    /// them. Every simulation starts from the state that the spend's public legs leave: its
    /// withdrawals and its deposits.
    pub fn after_spend(mut self, withdrawals: &[crate::ShieldedLeg], deposits: &[crate::ShieldedLeg]) -> Self {
        self.projection = Some(Projection::new(withdrawals, deposits));
        self
    }

    /// The state that the spend of `after_spend` leaves, once the planner has read what it needs.
    /// A caller simulates the plan from it, such as to quote what an intent returns.
    pub fn projected_state(&self) -> &[(Address, crate::Account)] {
        &self.projected
    }

    pub fn next<C: Chain>(&mut self, chain: &C) -> Result<Step, PlanError> {
        if let Some(retry) = self.retry.take() {
            return Ok(Step::Simulate(self.ask(retry)));
        }

        // Every step of the plan names one expiry, so the clock is read once, before any segment
        // plans, in the same call as the first segment's accounts. The payer rules read the
        // cluster's rent, and the minimum version age reads the principal's scope, so the Rent
        // sysvar and the scope come in the same call.
        if !self.clock_read {
            let Some(clock) = chain.account(&CLOCK_SYSVAR) else {
                let own_scope = self.terms.principal.and_then(|principal| own_scope_address(&principal).ok());
                let first: Vec<Address> =
                    [CLOCK_SYSVAR, RENT_SYSVAR].into_iter().chain(own_scope).chain(self.terms.book).collect();

                return Ok(Step::Fetch(self.with_first_accounts(chain, &first)?));
            };
            self.terms.expires_at = match self.fixed_expires_at {
                Some(fixed) => fixed,
                None => {
                    clock_unix_seconds(clock.data)?.checked_add(self.valid_for_seconds).ok_or(PlanError::BadClock)?
                }
            };
            self.clock_read = true;
        }

        if let (false, Some(principal)) = (self.age_read, self.terms.principal) {
            match governing_minimum(chain, &principal)? {
                ScopeRead::Fetch(addresses) => return Ok(Step::Fetch(addresses)),
                ScopeRead::Minimum(minimum) => {
                    let clock = chain.account(&CLOCK_SYSVAR).ok_or(PlanError::BadClock)?;
                    self.terms.age = VersionAge::at(minimum, clock.data)?;
                }
            }
            self.age_read = true;
        }

        if let (false, Some(principal)) = (self.book_read, self.terms.principal) {
            match limited_book(chain, &principal)? {
                LimitedBook::Fetch(addresses) => return Ok(Step::Fetch(addresses)),
                LimitedBook::Read(book) => self.terms.book = book,
            }
            self.book_read = true;
        }

        if let Some(projection) = self.projection.as_mut() {
            match projection.resolve(chain)? {
                Projected::Missing(addresses) => return Ok(Step::Fetch(addresses)),
                Projected::Ready(state) => {
                    let (addresses, accounts): (Vec<_>, Vec<_>) =
                        state.iter().map(|(address, account)| (*address, Some(account.clone()))).unzip();
                    self.after.insert_fetched(&addresses, accounts);
                    self.projected = state.to_vec();
                    self.projection = None;
                }
            }
        }

        loop {
            if self.intents.len() == self.segments.len() {
                return self.finish(chain).map(|plan| Step::Done(Box::new(plan)));
            }

            let overlay = Overlay { after: &self.after, base: chain };
            let instructions = self.instructions(chain)?;
            let fee = self.last.as_ref().map_or(0, |last| last.fee);
            let earlier = Earlier {
                instructions: &instructions,
                steps: &self.steps,
                terms: &self.terms,
                fee,
                chain: &overlay,
                measured: &self.measured,
                state: &self.projected,
            };
            let segment = self.segments.get_mut(self.intents.len()).ok_or(PlanError::OutOfOrder)?;

            let step = segment.next(&earlier).map_err(|error| explained(error, segment.implementation()))?;

            match step {
                SegmentStep::Fetch(addresses) => return Ok(Step::Fetch(addresses)),
                SegmentStep::Simulate(simulation) => return Ok(Step::Simulate(self.ask(simulation))),
                SegmentStep::Call(call) => return Ok(Step::Call(call)),
                SegmentStep::Shield(call) => return Ok(Step::Shield(call)),
                SegmentStep::Planned(segment) => self.add(*segment),
            }
        }
    }

    /// The transaction's instructions so far: the top-level built instructions, then one `execute`
    /// of every step.
    fn instructions<C: Chain>(&self, chain: &C) -> Result<Vec<Instruction>, PlanError> {
        let steps: Vec<&ExecuteStep> = self.steps.iter().collect();
        let execute = match steps.is_empty() {
            true => None,
            false => Some(self.terms.execute(self.payers, &steps, chain)?),
        };

        Ok(self.built.iter().cloned().chain(execute).collect())
    }

    /// `simulation` in the plan's heap frame, which `simulated` reads back.
    fn ask(&mut self, simulation: Simulation) -> Simulation {
        let framed = self.heap.applied(simulation);
        self.asked = Some(framed.clone());

        framed
    }

    /// `address` and, when nothing comes before the first segment, the accounts that its recipe
    /// fetches first.
    fn with_first_accounts<C: Chain>(&mut self, chain: &C, sysvars: &[Address]) -> Result<Vec<Address>, PlanError> {
        let first = match (&self.projection, self.segments.first_mut()) {
            (None, Some(segment)) => {
                let need = segment.accounts_to_fetch(chain);

                need.map_err(|error| explained(error, segment.implementation()))?.addresses
            }
            _ => Vec::new(),
        };

        Ok(sysvars.iter().copied().chain(first.into_iter().filter(|first| !sysvars.contains(first))).collect())
    }

    /// Reads the answer of the remote endpoint that `next` asked for.
    pub fn called(&mut self, answer: RemoteAnswer) -> Result<(), PlanError> {
        self.segments.get_mut(self.intents.len()).ok_or(PlanError::OutOfOrder)?.called(answer)
    }

    /// Reads the result of the simulation that `next` asked for. A simulation that ran out of heap
    /// runs again in the next frame, and the plan keeps that frame.
    pub fn simulated(&mut self, result: SimulationResult) -> Result<(), PlanError> {
        let asked = self.asked.take();
        let larger = asked.as_ref().and_then(|asked| self.heap.after_run(asked, &result));

        if let (Some(larger), Some(asked)) = (larger, asked) {
            self.heap = larger;
            self.retry = Some(asked);

            return Ok(());
        }

        self.segments.get_mut(self.intents.len()).ok_or(PlanError::OutOfOrder)?.simulated(result)
    }

    /// Keeps the segment's step or its built instructions, and the state after it for the next
    /// segment. The `execute` follows every top-level built instruction.
    fn add(&mut self, segment: Segment) {
        let start = self.built.len();
        let (verify, span) = match segment.delivered {
            Delivered::Execute(step) => {
                self.steps.push(step);
                (Some(start), start..start.saturating_add(1))
            }
            Delivered::Direct(step) => {
                self.direct = Some(step);
                self.built.extend(segment.built);
                (None, start..self.built.len())
            }
            Delivered::BuiltOnly => {
                self.built.extend(segment.built);
                (None, start..self.built.len())
            }
        };

        let new_signatures: Vec<_> = segment
            .signatures
            .into_iter()
            .filter(|signature| !self.signatures.iter().any(|known| known.address == signature.address))
            .collect();
        self.signatures.extend(new_signatures);

        self.after.update_observed(segment.observed);
        self.measured.push(segment.measured);
        self.last = Some(Measured {
            fee: segment.fee,
            units_consumed: segment.units_consumed,
            units_by_instruction: segment.units_by_instruction,
            loaded_accounts_data_size: segment.loaded_accounts_data_size,
        });
        self.frozen = self.frozen.take().or(segment.frozen);
        self.messages.push(segment.message);
        self.intents.push(PlannedIntent { verify, span, ..segment.intent });
    }

    /// The last simulation ran the whole transaction, so it measures the budget. A provider's
    /// transaction keeps its own budget and priority fee, and is the whole plan.
    fn finish<C: Chain>(&mut self, chain: &C) -> Result<Plan, PlanError> {
        let instructions = self.instructions(chain)?;
        let direct = self.direct.as_ref().map(|step| self.terms.execute(self.payers, &[step], chain)).transpose()?;
        let last = self.last.take().ok_or(PlanError::OutOfOrder)?;
        let frozen = self.frozen.take();

        if frozen.is_some() && self.intents.len() > 1 {
            return Err(PlanError::RemoteTransaction(
                "a provider's transaction is the whole plan, with no other intent",
            ));
        }

        if let [intent] = self.intents.as_mut_slice() {
            intent.direct = direct;
        }

        let transaction = match &frozen {
            Some(frozen) => frozen.transaction.clone(),
            None => Transaction {
                fee_payer: *self.payers.fee,
                instructions,
                budget: Budget::measured(last.units_consumed, last.loaded_accounts_data_size, self.heap.bytes()),
                priority_fee_lamports: self.priority_fee_lamports,
            },
        };

        let messages = core::mem::take(&mut self.messages);
        let header = MessageHeader { cluster: Some(&self.cluster), fee_lamports: transaction.fee() };
        let message = plan_message(&header, &messages);

        Ok(Plan {
            message,
            intents: core::mem::take(&mut self.intents),
            transaction,
            signatures: core::mem::take(&mut self.signatures),
            units_consumed: last.units_consumed,
            units_by_instruction: last.units_by_instruction,
            frozen,
        })
    }
}

#[cfg(test)]
mod tests {
    use intents_spec::AccountRole;

    use super::*;
    use crate::test_support::*;
    use crate::{Account, AccountMap, AccountMeta, PlanRequest, SignerRole};

    const FEE_PAYER: &str = "5ZWj7a1f8tWkjBESHKgrLmXshuXxqeY9SYcfbshpAqPG";
    const FROM: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const TO: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
    const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
    const ATA_RENT: u64 = 2_039_280;
    const SOL: u64 = 1_000_000_000;

    fn mint(owner: &str) -> Account {
        Account { owner: account(owner), lamports: 1_461_600, data: [&[0; 44][..], &[6], &[0; 37]].concat() }
    }

    fn usdc(owner: &str, amount: u64) -> Account {
        Account {
            owner: account(TOKEN_PROGRAM),
            lamports: ATA_RENT,
            data: token_account(account(USDC), account(owner), amount),
        }
    }

    fn wallet(lamports: u64) -> Account {
        Account { owner: Address::default(), lamports, data: Vec::new() }
    }

    fn fetch(
        planner: &mut Planner<'_>,
        accounts: &mut AccountMap,
        answer: impl Fn(&Address) -> Option<Account>,
    ) -> Step {
        let Ok(Step::Fetch(addresses)) = planner.next(accounts) else { panic!("the planner does not fetch") };
        let fetched = addresses.iter().map(&answer).collect();
        accounts.insert_fetched(&addresses, fetched);

        planner.next(accounts).unwrap()
    }

    fn simulation(step: Step) -> Simulation {
        let Step::Simulate(simulation) = step else { panic!("the step is not a simulation") };

        simulation
    }

    /// The accounts of the SPL transfer by address: the fee payer's wallet, the source ATA with
    /// 500 USDC, `destination` as the receiver's ATA, and a mint for each other account.
    fn spl_accounts(destination: Option<Account>) -> impl Fn(&Address) -> Option<Account> {
        let ata = |owner: &str| {
            intents_engine::associated_token_account(&account(owner), &account(USDC), &account(TOKEN_PROGRAM))
        };
        let (source, receiver) = (ata(FROM), ata(TO));

        move |address| match Some(*address) {
            known if known == Some(account(FEE_PAYER)) => Some(wallet(SOL)),
            known if known == source => Some(usdc(FROM, 500_000_000)),
            known if known == receiver => destination.clone(),
            _ => Some(mint(TOKEN_PROGRAM)),
        }
    }

    /// The SPL transfer up to its final simulation, after one fetch. The observed accounts are the
    /// fee payer, the destination ATA, and the source ATA, in that order.
    fn spl_final_simulation(planner: &mut Planner<'_>, accounts: &mut AccountMap) -> Simulation {
        simulation(fetch(planner, accounts, spl_accounts(None)))
    }

    /// The clock and the first segment's accounts arrive in one call.
    #[test]
    fn the_first_fetch_holds_the_clock_and_the_segments_accounts() {
        let documents = Compiled::spl_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();

        let Ok(Step::Fetch(addresses)) = planner.next(&AccountMap::default()) else {
            panic!("the planner does not fetch")
        };

        assert_eq!(addresses.first(), Some(&CLOCK_SYSVAR));
        assert!(addresses.contains(&account(FEE_PAYER)), "{addresses:?}");
        assert_eq!(addresses.iter().filter(|address| **address == CLOCK_SYSVAR).count(), 1);
    }

    #[test]
    fn a_fixed_expiry_replaces_the_clock_plus_the_lifetime() {
        let documents = Compiled::spl_transfer();
        let own = request(&[&documents], 5_000);
        let fixed = PlanRequest { expires_at: Some(NOW + 7), ..own.clone() };

        let expiry_after_first_step = |request: &PlanRequest<'_>| {
            let mut planner = Planner::new(request, SCRATCH).unwrap();
            let _ = planner.next(&chain());

            planner.clock_read.then_some(planner.terms.expires_at)
        };

        assert_eq!(expiry_after_first_step(&own), Some(NOW + own.valid_for_seconds));
        assert_eq!(expiry_after_first_step(&fixed), Some(NOW + 7));
    }

    fn spl_result(source_after: u64, fee_payer_after: u64) -> SimulationResult {
        SimulationResult {
            accounts: vec![Some(wallet(fee_payer_after)), Some(usdc(TO, 100_000_000)), Some(usdc(FROM, source_after))],
            units_consumed: Some(30_000),
            ..SimulationResult::default()
        }
    }

    #[test]
    fn plans_a_static_transfer() {
        let documents = Compiled::spl_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();
        let mut accounts = chain();

        let final_run = spl_final_simulation(&mut planner, &mut accounts);
        assert_eq!(final_run.observe.len(), 3);

        planner.simulated(spl_result(400_000_000, SOL - 15_000 - ATA_RENT)).unwrap();
        let Ok(Step::Done(plan)) = planner.next(&accounts) else { panic!("the plan is done") };

        assert_eq!(
            plan.message,
            format!(
                "solana.org/splToken.transfer@1.0.5\n\ntransfer 100 {USDC} from {FROM} to {TO}\n\nChecked: none (simulation only)\nRent: up to 0.00203928 SOL from {FEE_PAYER}\n\nFee: 0.000015 SOL from \
                 {FEE_PAYER}\nNetwork: Mainnet"
            )
        );
        assert_eq!(plan.intents[0].display, format!("Send 100 {USDC} to 9WzD…AWWM"));
        assert_eq!(
            plan.intents[0].guarantees,
            [
                format!("At most 100 {USDC} leaves {FROM}"),
                format!(
                    "No other SOL or token leaves {FROM}, nor SOL from an account that it can withdraw or close, and its token accounts keep their owner and close authority without granting any new or larger delegation"
                ),
                format!("At least 100 {USDC} arrives in {TO}"),
            ]
        );
        assert_eq!(plan.transaction.budget.compute_unit_limit, 36_000);
        assert_eq!(plan.transaction.priority_fee_lamports, 5_000);
        assert_eq!(
            plan.signatures.iter().map(|signature| signature.role.clone()).collect::<Vec<_>>(),
            [SignerRole::FeePayer, SignerRole::Input("from".into())]
        );
    }

    /// The idempotent create names the rent payer and creates nothing, because the receiver's ATA
    /// exists.
    #[test]
    fn plans_a_transfer_to_an_existing_token_account() {
        let documents = Compiled::spl_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();
        let mut accounts = chain();

        simulation(fetch(&mut planner, &mut accounts, spl_accounts(Some(usdc(TO, 0)))));

        planner.simulated(spl_result(400_000_000, SOL - 15_000)).unwrap();

        assert!(matches!(planner.next(&accounts), Ok(Step::Done(_))));
    }

    /// The rent payer pays only the fee, so another signer funded the new token account.
    #[test]
    fn rent_that_another_signer_pays_is_not_the_rent_payers() {
        let documents = Compiled::spl_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();
        let mut accounts = chain();
        spl_final_simulation(&mut planner, &mut accounts);

        planner.simulated(spl_result(400_000_000, SOL - 15_000)).unwrap();
        let Ok(Step::Done(plan)) = planner.next(&accounts) else { panic!("the plan is done") };

        assert!(plan.message.contains("Checked: none (simulation only)\n\nFee:"), "{}", plan.message);
    }

    #[test]
    fn a_broken_guarantee_fails_the_plan() {
        let documents = Compiled::spl_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();
        spl_final_simulation(&mut planner, &mut chain());

        let failed = planner.simulated(spl_result(300_000_000, SOL - 15_000 - ATA_RENT));

        assert_eq!(failed, Err(PlanError::CheckFailed(format!("At most 100 {USDC} leaves {FROM}"))));
    }

    #[test]
    fn a_fee_payer_that_loses_more_than_the_fee_and_the_rent_fails_the_plan() {
        let documents = Compiled::spl_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();
        spl_final_simulation(&mut planner, &mut chain());

        let failed = planner.simulated(spl_result(400_000_000, SOL / 2));

        assert!(
            failed.is_err_and(|error| matches!(error, PlanError::CheckFailed(check) if check.contains("fee payer")))
        );
    }

    /// A registry plan, up to its final simulation and then planned.
    fn registry_plan(documents: &Compiled) -> (Simulation, Plan) {
        let request = PlanRequest { delivery: crate::Delivery::Registry, ..request(&[documents], 5_000) };
        let mut planner = Planner::new(&request, SCRATCH).unwrap();
        let mut accounts = chain();

        let simulated = simulation(answer_fetches(&mut planner, &mut accounts, spl_accounts(None)));
        planner.simulated(spl_result(400_000_000, SOL - 15_000 - ATA_RENT)).unwrap();
        let Ok(Step::Done(plan)) = planner.next(&accounts) else { panic!("the plan is done") };

        (simulated, *plan)
    }

    /// The segment's one simulation is one `execute`, which builds the two instructions again and
    /// runs them under the guards. A fully checked intent states no checks.
    #[test]
    fn a_registry_plan_is_one_execute() {
        let (simulated, plan) = registry_plan(&Compiled::spl_transfer());
        let [execute] = simulated.transaction.instructions.as_slice() else { panic!("one instruction") };

        assert_eq!(execute.program, crate::registry::REGISTRY_PROGRAM);
        assert!(execute.data.starts_with(&intents_spec::EXECUTE));
        assert_eq!((plan.intents[0].verify, plan.intents[0].span.clone()), (Some(0), 0..1));
        assert_eq!(plan.intents[0].built.len(), 2);
        assert_eq!(plan.transaction.instructions.len(), 1);
        assert_eq!(plan.transaction.budget.heap_size, crate::DEFAULT_HEAP_SIZE);
        assert!(plan.message.contains("\nRent: up to 0.00203928 SOL"), "{}", plan.message);
        assert!(!plan.message.contains("Checked:"), "{}", plan.message);
    }

    /// A simulation that runs out of the default heap frame runs again in 64 KiB, and the plan
    /// requests that frame. Every other part of the simulation stays the same.
    #[test]
    fn a_simulation_that_runs_out_of_heap_runs_again_in_a_larger_frame() {
        let documents = Compiled::spl_transfer();
        let request = PlanRequest { delivery: crate::Delivery::Registry, ..request(&[&documents], 5_000) };
        let mut planner = Planner::new(&request, SCRATCH).unwrap();
        let mut accounts = chain();
        let first = simulation(answer_fetches(&mut planner, &mut accounts, spl_accounts(None)));
        assert_eq!(first.transaction.budget, Budget::UNMEASURED);

        let ran_out = SimulationResult {
            error: Some("InstructionError(0, ProgramFailedToComplete)".into()),
            logs: vec![
                "Program x failed: Access violation writing 8 bytes at address 0x300008010 (in unallocated region)"
                    .into(),
            ],
            ..SimulationResult::default()
        };
        planner.simulated(ran_out).unwrap();
        let again = simulation(planner.next(&accounts).unwrap());
        let larger = Budget { heap_size: 64 * 1024, ..Budget::UNMEASURED };
        assert_eq!(
            again,
            Simulation { transaction: Transaction { budget: larger, ..first.transaction.clone() }, ..first }
        );

        planner.simulated(spl_result(400_000_000, SOL - 15_000 - ATA_RENT)).unwrap();
        let Ok(Step::Done(plan)) = planner.next(&accounts) else { panic!("the plan is done") };

        assert_eq!(plan.transaction.budget.heap_size, 64 * 1024);
        assert!(plan.transaction.budget.requests_larger_heap());
    }

    /// A `runs: direct` intent runs its built instructions at the top level. It keeps its step as a
    /// one-step `execute`, which the transaction does not hold, and its text names the check that
    /// runs.
    #[test]
    fn a_direct_intent_plans_its_built_instructions() {
        let implementation =
            include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json")
                .replacen(r#""kind": "implementation","#, r#""kind": "implementation", "runs": "direct","#, 1);
        let documents =
            Compiled::compile(&implementation, include_str!("../../../../fixtures/intents/spl-token-transfer.json"));
        let (simulated, plan) = registry_plan(&documents);
        let intent = &plan.intents[0];

        assert_eq!(simulated.transaction.instructions, intent.built);
        assert_eq!(plan.transaction.instructions, intent.built);
        assert_eq!((intent.verify, intent.span.clone()), (None, 0..2));
        assert!(intent.direct.as_ref().is_some_and(|step| step.data.starts_with(&intents_spec::EXECUTE)));
        assert!(plan.message.contains("\n\nChecked: stored execute only\n"), "{}", plan.message);
    }

    fn builder_planner(documents: &Compiled) -> (Planner<'_>, AccountMap) {
        let mut planner = Planner::new(&request(&[documents], 5_000), SCRATCH).unwrap();
        let mut accounts = chain();
        let step = fetch(&mut planner, &mut accounts, |_| Some(mint(TOKEN_2022_PROGRAM)));
        assert!(matches!(step, Step::Simulate(_)));

        (planner, accounts)
    }

    #[test]
    fn refuses_a_shielded_intent_beside_another_answered_intent() {
        let shielded = Compiled::privacy_transfer();
        let static_transfer = Compiled::system_transfer(SYSTEM_TRANSFER);

        assert!(Planner::new(&request(&[&shielded, &static_transfer], 0), SCRATCH).is_ok());
        assert_eq!(
            Planner::new(&request(&[&shielded, &shielded], 0), SCRATCH).err(),
            Some(PlanError::ShieldedNotAlone)
        );
    }

    #[test]
    fn a_builder_simulation_creates_scratch_first() {
        let documents = Compiled::token_2022_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();
        let simulation = simulation(fetch(&mut planner, &mut chain(), |_| Some(mint(TOKEN_2022_PROGRAM))));
        let [create, call] = simulation.transaction.instructions.as_slice() else { panic!("two instructions") };

        assert_eq!(simulation.transaction.fee_payer, account(FEE_PAYER));
        assert_eq!(simulation.transaction.budget, Budget::UNMEASURED);
        assert_eq!(simulation.observe, [SCRATCH]);
        assert_eq!(create.accounts.get(1), Some(&AccountMeta { address: SCRATCH, role: AccountRole::WritableSigner }));
        assert_eq!(create.data.get(20..), Some(&BUILDER.0[..]));
        assert_eq!(call.program, BUILDER);
        assert_eq!(call.accounts.last(), Some(&AccountMeta { address: SCRATCH, role: AccountRole::WritableSigner }));
    }

    #[test]
    fn more_accounts_run_another_round_and_the_placeholder_becomes_the_rent_payer() {
        let documents = Compiled::token_2022_transfer();
        let (mut planner, accounts) = builder_planner(&documents);
        let hook = Address([8; 32]);

        planner.simulated(more_accounts(&[hook])).unwrap();
        let second = simulation(planner.next(&accounts).unwrap());
        let call = &second.transaction.instructions[1];
        assert_eq!(call.accounts.get(10), Some(&AccountMeta { address: hook, role: AccountRole::Readonly }));
        let last = u8::try_from(call.accounts.len() - 1).unwrap();

        planner.simulated(built_with_rent_payer(last)).unwrap();
        let final_run = simulation(planner.next(&accounts).unwrap());
        let transfer = final_run.transaction.instructions.first().unwrap();

        assert_eq!(transfer.accounts.first().map(|meta| meta.address), Some(account(FROM)));
    }

    #[test]
    fn a_refusal_and_a_failed_simulation_end_the_plan() {
        let documents = Compiled::token_2022_transfer();
        let (mut planner, _) = builder_planner(&documents);
        let refusal = planner.simulated(refused("nonTransferable", "the mint is non-transferable"));

        assert_eq!(
            refusal,
            Err(PlanError::Refused { code: "nonTransferable".into(), message: "the mint is non-transferable".into() })
        );

        let (mut planner, _) = builder_planner(&documents);
        let failed = SimulationResult { error: Some("InsufficientFunds".into()), ..SimulationResult::default() };

        assert!(planner.simulated(failed).is_err_and(|error| matches!(error, PlanError::Simulation { .. })));
    }

    /// The placeholder is the only way that a build signs for a payer that is no signer input. A
    /// build that names the fee payer at its address as a signer fails.
    #[test]
    fn a_build_that_signs_for_the_fee_payer_at_its_address_fails() {
        let documents = Compiled::token_2022_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();
        let first = simulation(fetch(&mut planner, &mut chain(), |_| Some(mint(TOKEN_2022_PROGRAM))));
        let call_accounts = u8::try_from(first.transaction.instructions[1].accounts.len()).unwrap();
        let fee_payer = account(FEE_PAYER);

        let signed = built_naming_inline(fee_payer, call_accounts, AccountRole::ReadonlySigner);
        assert_eq!(planner.simulated(signed), Err(PlanError::PayerSigner(fee_payer)));
    }

    #[test]
    fn a_builder_gets_four_rounds() {
        let documents = Compiled::token_2022_transfer();
        let (mut planner, accounts) = builder_planner(&documents);

        for round in 1u8..4 {
            planner.simulated(more_accounts(&[Address([round; 32])])).unwrap();
            simulation(planner.next(&accounts).unwrap());
        }

        planner.simulated(more_accounts(&[Address([9; 32])])).unwrap();

        assert!(planner.next(&accounts).is_err_and(|error| error == PlanError::TooManyRounds));
    }

    /// One message names one cluster, so a plan cannot hold implementations of two.
    #[test]
    fn refuses_implementations_of_two_clusters() {
        let mainnet = Compiled::spl_transfer();
        let devnet = Compiled::compile(
            &include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json")
                .replace("5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d", "devnet"),
            include_str!("../../../../fixtures/intents/spl-token-transfer.json"),
        );

        assert!(matches!(Planner::new(&request(&[&mainnet, &devnet], 0), SCRATCH), Err(PlanError::ClustersDiffer)));
    }

    #[test]
    fn steps_run_in_order() {
        let documents = Compiled::token_2022_transfer();
        let mut planner = Planner::new(&request(&[&documents], 5_000), SCRATCH).unwrap();

        assert_eq!(planner.simulated(SimulationResult::default()), Err(PlanError::OutOfOrder));

        let (mut planner, accounts) = builder_planner(&documents);

        assert!(planner.next(&accounts).is_err_and(|error| error == PlanError::OutOfOrder));
    }

    /// Answers each fetch with `answer` until the planner asks for something else.
    fn answer_fetches(
        planner: &mut Planner<'_>,
        accounts: &mut AccountMap,
        answer: impl Fn(&Address) -> Option<Account>,
    ) -> Step {
        loop {
            match planner.next(accounts).unwrap() {
                Step::Fetch(addresses) => accounts.insert_fetched(&addresses, addresses.iter().map(&answer).collect()),
                step @ (Step::Simulate(_) | Step::Call(_) | Step::Shield(_) | Step::Done(_)) => return step,
            }
        }
    }

    /// The fee payer, the sender, and the receiver after a System transfer, in the order that the
    /// simulation observes them.
    fn transfer_result(fee_payer: u64, from: u64, to: u64) -> SimulationResult {
        SimulationResult {
            accounts: vec![Some(wallet(fee_payer)), Some(wallet(from)), Some(wallet(to))],
            units_consumed: Some(300),
            ..SimulationResult::default()
        }
    }

    const QUARTER: u64 = SOL / 4;
    const TRANSFER_FEE: u64 = 10_000;

    /// Two transfers of a quarter SOL each, planned up to the simulation of the second segment.
    fn second_segment(planner: &mut Planner<'_>, accounts: &mut AccountMap) -> Simulation {
        let first = simulation(answer_fetches(planner, accounts, |_| Some(wallet(10 * SOL))));
        assert_eq!(first.transaction.instructions.len(), 1);
        assert_eq!(first.observe, [account(FEE_PAYER), account(FROM), account(TO)]);

        planner.simulated(transfer_result(10 * SOL - TRANSFER_FEE, 10 * SOL - QUARTER, 10 * SOL + QUARTER)).unwrap();
        let second = simulation(planner.next(accounts).unwrap());
        assert_eq!(second.transaction.instructions.first(), first.transaction.instructions.first());

        second
    }

    #[test]
    fn a_later_intent_runs_after_the_earlier_ones() {
        let documents = Compiled::system_transfer(SYSTEM_TRANSFER);
        let mut planner = Planner::new(&request(&[&documents, &documents], 0), SCRATCH).unwrap();
        let mut accounts = chain();

        assert_eq!(second_segment(&mut planner, &mut accounts).transaction.instructions.len(), 2);

        let after = transfer_result(10 * SOL - TRANSFER_FEE, 10 * SOL - 2 * QUARTER, 10 * SOL + 2 * QUARTER);
        planner.simulated(after).unwrap();
        let Ok(Step::Done(plan)) = planner.next(&accounts) else { panic!("the plan is done") };

        assert_eq!(plan.intents.iter().map(|intent| intent.span.clone()).collect::<Vec<_>>(), [0..1, 1..2]);
        assert_eq!(plan.transaction.instructions.len(), 2);
        assert_eq!(plan.signatures.len(), 2);
    }

    /// The second segment's checks start from the state after the first, so each segment answers
    /// only for what it moves.
    #[test]
    fn each_segment_answers_for_its_own_changes() {
        let documents = Compiled::system_transfer(SYSTEM_TRANSFER);
        let mut planner = Planner::new(&request(&[&documents, &documents], 0), SCRATCH).unwrap();
        second_segment(&mut planner, &mut chain());

        let after = transfer_result(10 * SOL - TRANSFER_FEE, 10 * SOL - 3 * QUARTER, 10 * SOL + 3 * QUARTER);

        assert!(planner.simulated(after).is_err_and(|error| matches!(error, PlanError::CheckFailed(_))));
    }

    #[test]
    fn one_message_holds_every_intent() {
        let documents = Compiled::system_transfer(SYSTEM_TRANSFER);
        let mut planner = Planner::new(&request(&[&documents, &documents], 0), SCRATCH).unwrap();
        let mut accounts = chain();
        second_segment(&mut planner, &mut accounts);

        let after = transfer_result(10 * SOL - TRANSFER_FEE, 10 * SOL - 2 * QUARTER, 10 * SOL + 2 * QUARTER);
        planner.simulated(after).unwrap();
        let Ok(Step::Done(plan)) = planner.next(&accounts) else { panic!("the plan is done") };
        let transfer = format!("transfer 0.25 SOL from {FROM} to {TO}");

        let identity = "solana.org/system.token.transfer@1.0.3";
        assert!(plan.message.starts_with(&format!("{identity}\n\n{transfer}")));
        assert!(plan.message.contains(&format!("\n\n{identity}\n\n{transfer}")));
        assert_eq!(plan.message.matches(identity).count(), 2);
        assert_eq!(plan.message.matches("Network:").count(), 1);
        assert!(!plan.message.contains("||"));
    }

    #[test]
    fn a_plan_holds_an_intent() {
        let documents = Compiled::spl_transfer();
        let request = PlanRequest { intents: Vec::new(), ..request(&[&documents], 0) };

        assert!(Planner::new(&request, SCRATCH).is_err_and(|error| error == PlanError::NoIntents));
    }
}
