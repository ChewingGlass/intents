//! Checks the simulation of the final transaction against each postcondition and the payer rules
//! of `DESIGN.md`, section 4.5. Each check compares an account before the transaction with the
//! same account after it.

use intents_engine::{NoAccounts, Recipe, Rent};
use intents_spec::wire::ImplementationAddresses;
use intents_spec::PostConditionV1;
use intents_spec::Range;
use intents_spec::{Address, Check, Holding};

use crate::remote::signer_inputs;
use crate::{Account, Instruction, PlanError};
use intents_engine::token::{TokenAccount, TokenIdentity};
use intents_engine::DeclaredKind;
use intents_guards::{
    declared_authorities_hold, sol_controller, sol_held, span_signers, Guard, GuardError, GuardedAccount, Meta,
};
use intents_render::{OutputValues, Values};

/// An account of the transaction before and after it. An account that does not exist has no
/// lamports and no data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) address: Address,
    pub(crate) before: Account,
    pub(crate) after: Account,
}

impl Snapshot {
    /// The lamports that the account gained, when the transaction created it or grew its data. An
    /// account that ends a System account with no data is not created, whatever it gained.
    fn landed_in_created_or_grown(&self) -> u64 {
        let created = plain_system(&self.before) && !plain_system(&self.after);
        let grown = self.after.data.len() > self.before.data.len();

        match created || grown {
            true => self.after.lamports.saturating_sub(self.before.lamports),
            false => 0,
        }
    }

    /// The spare rent of an account that existed before the transaction, which its growth used in
    /// place of new lamports. Anyone can take that spare before the call lands, as the scope guard's
    /// `release` does, so the rent payer must be able to fund the whole growth.
    fn spare_spent(&self, rent: &Rent) -> u64 {
        let (before, after) = (self.before.data.len(), self.after.data.len());
        if plain_system(&self.before) || after <= before {
            return 0;
        }

        let minimum = |len: usize| u64::try_from(len).ok().and_then(|len| rent.exempt_minimum(len)).unwrap_or(0);
        let growth = minimum(after).saturating_sub(minimum(before));

        growth.saturating_sub(self.landed_in_created_or_grown())
    }
}

fn plain_system(account: &Account) -> bool {
    account.owner == Address::default() && account.data.is_empty()
}

fn closed(account: &Account) -> bool {
    account.lamports == 0 || plain_system(account)
}

fn token_account(account: &Account) -> Option<TokenAccount<'_>> {
    if closed(account) {
        return None;
    }

    TokenAccount::parse(&account.owner, &account.data)
}

fn token_identity(account: &Account) -> Option<TokenIdentity> {
    token_account(account)?.identity()
}

pub(crate) fn guarded<'a>(address: &'a Address, account: &'a Account) -> GuardedAccount<'a> {
    GuardedAccount { address, owner: &account.owner, lamports: account.lamports, data: &account.data }
}

/// Verification reads accounts from the snapshots, never through the chain. The values that it
/// reads are addresses and amounts, which need no account data.
pub(crate) struct Verification<'v, 'a> {
    values: Values<'v, 'a, NoAccounts>,
    outputs: &'v [u8],
    snapshots: &'v [Snapshot],
    instructions: &'v [Instruction],
    fee: u64,
    signer_inputs: Vec<Address>,
    /// The payers that are no signer input, which rule 5 guards as a signer input under
    /// `noOtherOutflows`.
    measured_payers: Vec<Address>,
    account_kinds: Vec<DeclaredKind<'a>>,
    /// The lamports that `execute` moves from the rent payer to the builder's result account.
    result_top_up: u64,
    /// The cluster's rent, which prices the growth of an account that holds spare rent.
    rent: Option<Rent>,
}

impl<'v, 'a> Verification<'v, 'a> {
    pub(crate) fn new(
        recipe: &'v Recipe<'a>,
        outputs: &'v [u8],
        snapshots: &'v [Snapshot],
        instructions: &'v [Instruction],
        fee: u64,
    ) -> Result<Self, PlanError> {
        let values = Values { outputs: OutputValues::Stated(outputs), ..Values::new(recipe, &NoAccounts) };
        let account_kinds = recipe.account_kinds()?.collect::<Result<_, _>>()?;
        let signer_inputs = signer_inputs(recipe)?;

        Ok(Self {
            values,
            outputs,
            snapshots,
            instructions,
            fee,
            measured_payers: recipe.payers().measured(&signer_inputs).copied().collect(),
            signer_inputs,
            account_kinds,
            result_top_up: 0,
            rent: None,
        })
    }

    /// The rent payer also funds this top-up of the builder's result account.
    pub(crate) fn with_result_top_up(self, lamports: u64) -> Self {
        Self { result_top_up: lamports, ..self }
    }

    pub(crate) fn with_rent(self, rent: Rent) -> Self {
        Self { rent: Some(rent), ..self }
    }

    /// `guarantees` holds the message of each postcondition, in the order of `conditions`, for the
    /// error when one does not hold.
    pub(crate) fn check(&self, guarantees: &[String]) -> Result<(), PlanError> {
        self.check_payers()?;
        self.check_signer_authorities()?;
        self.check_kept_authorities()?;

        let conditions = self.conditions()?;

        conditions.iter().zip(guarantees).try_for_each(|(condition, guarantee)| {
            if self.holds(condition, &conditions)? {
                return Ok(());
            }

            Err(PlanError::CheckFailed(guarantee.clone()))
        })
    }

    /// Each payer loses at most the fee that it pays, the rent of the accounts that it funds, and the
    /// SOL that an outflow postcondition lets it send. A payer that is no signer input loses no token.
    fn check_payers(&self) -> Result<(), PlanError> {
        let payers = self.values.recipe.payers();
        let fee_payer = *payers.fee;
        let rent_payer = *payers.rent;
        let fee_payer_allowance = self.payer_allowance(&fee_payer).saturating_add(self.sol_outflow(&fee_payer)?);

        let fee_payer_loss = self.sol_loss(&fee_payer)?;

        if fee_payer_loss > fee_payer_allowance {
            return Err(PlanError::CheckFailed(format!(
                "the fee payer loses {fee_payer_loss} lamports, more than the {fee_payer_allowance} of the fee and the new accounts' rent"
            )));
        }

        let rent_payer_allowance = self.payer_allowance(&rent_payer).saturating_add(self.sol_outflow(&rent_payer)?);
        let rent_payer_loss = self.sol_loss(&rent_payer)?;

        if rent_payer_loss > rent_payer_allowance {
            return Err(PlanError::CheckFailed(format!(
                "the rent payer loses {rent_payer_loss} lamports, more than the {rent_payer_allowance} of the new accounts' rent"
            )));
        }

        let conditions = self.conditions()?;
        for payer in &self.measured_payers {
            if !self.no_other_outflows(payer, &conditions)? {
                return Err(PlanError::CheckFailed("a payer that is no signer input loses a token".into()));
            }
        }

        Ok(())
    }

    fn check_signer_authorities(&self) -> Result<(), PlanError> {
        if !self.declared_authorities_hold()? {
            return Err(PlanError::CheckFailed(
                "an authority that a signer holds in an account of a declared kind changes".into(),
            ));
        }

        Ok(())
    }

    /// The guards of rule 3 that `execute` evaluates, with the same evaluator: the authorities
    /// of each native kind, the supply of each mint of a signer, and the accounts that held nothing.
    fn check_kept_authorities(&self) -> Result<(), PlanError> {
        let named = self.instructions.iter().flat_map(|instruction| {
            instruction.accounts.iter().map(|meta| Meta { address: meta.address, role: meta.role })
        });
        let signers = span_signers(named, self.values.recipe.payers().fee);
        let before: Vec<GuardedAccount<'_>> =
            self.snapshots.iter().map(|snapshot| guarded(&snapshot.address, &snapshot.before)).collect();
        let after: Vec<GuardedAccount<'_>> =
            self.snapshots.iter().map(|snapshot| guarded(&snapshot.address, &snapshot.after)).collect();
        let signer_inputs: Vec<_> = self.values.recipe.present_signers()?.collect::<Result<_, _>>()?;
        let guard = Guard {
            recipe: self.values.recipe,
            outputs: self.outputs,
            accounts: &before,
            rent_cap: 0,
            signers: &signers,
            signer_inputs: &signer_inputs,
        };

        guard.authorities_hold(&after).map_err(|error| match error {
            GuardError::Violated => PlanError::CheckFailed(
                "an authority that a signer holds changes, a new token account escapes its owner, or a mint grows past its inflows"
                    .into(),
            ),
            other @ (GuardError::Engine(_)
            | GuardError::SeveralAccounts
            | GuardError::NoInflowAccount
            | GuardError::Overflow
            | GuardError::InflowToClosed
            | GuardError::ConflictingDelegation
            | GuardError::UnsupportedAccount) => PlanError::Guard(other),
        })
    }

    /// Whether each declared authority that a signer input or a measured payer holds before the
    /// transaction keeps its bytes after it.
    fn declared_authorities_hold(&self) -> Result<bool, PlanError> {
        let guarded = |snapshot: &'v Snapshot, account: &'v Account| GuardedAccount {
            address: &snapshot.address,
            owner: &account.owner,
            lamports: account.lamports,
            data: &account.data,
        };

        let kept = [&self.signer_inputs[..], &self.measured_payers].concat();

        self.snapshots.iter().try_fold(true, |hold, snapshot| {
            let (before, after) = (guarded(snapshot, &snapshot.before), guarded(snapshot, &snapshot.after));

            let held = declared_authorities_hold(&self.account_kinds, &kept, &before, &after);

            Ok::<_, PlanError>(hold && held.map_err(PlanError::Guard)?)
        })
    }

    fn conditions(&self) -> Result<Vec<&PostConditionV1>, PlanError> {
        let interface = self.values.recipe.interface().post_conditions()?.iter();
        let implementation = self.values.recipe.implementation().implementation_post_conditions()?.iter();

        Ok(interface.chain(implementation).collect())
    }

    fn holds(&self, condition: &&PostConditionV1, all: &[&PostConditionV1]) -> Result<bool, PlanError> {
        let address = |value| self.values.address(value);
        let bound = |value| self.values.bound(value);

        match condition.decode()? {
            Check::Outflow { from, mint, max } => Ok(self.outflow(&address(from)?, &address(mint)?)? <= bound(max)?),
            Check::Inflow { to, mint, min } => Ok(self.inflow(&address(to)?, &address(mint)?) >= bound(min)?),
            Check::NoOtherOutflows { from } => self.no_other_outflows(&address(from)?, all),
            // The shared snapshot already checks these conditions together.
            Check::Delegates { .. } | Check::NoDelegate { .. } => Ok(true),
            Check::InvokesOnly { programs } => self.invokes_only(programs),
            Check::Closes { from, mint } => Ok(self.closes(&address(from)?, &address(mint)?)),
        }
    }

    /// What `from` loses of `mint`. A SOL outflow leaves out what `from` pays as a payer.
    fn outflow(&self, from: &Address, mint: &Address) -> Result<u128, PlanError> {
        if *mint == Address::default() {
            return Ok(u128::from(self.sol_loss(from)?.saturating_sub(self.payer_allowance(from))));
        }

        Ok(u128::try_from(self.token_change(from, mint).saturating_neg()).unwrap_or(0))
    }

    fn inflow(&self, to: &Address, mint: &Address) -> u128 {
        if *mint == Address::default() {
            let gain = self
                .snapshot(to)
                .map_or(0, |snapshot| snapshot.after.lamports.saturating_sub(snapshot.before.lamports));

            return u128::from(gain);
        }

        u128::try_from(self.token_change(to, mint)).unwrap_or(0)
    }

    /// No balance of `from` goes down, except as an outflow postcondition or a payer role allows.
    fn no_other_outflows(&self, from: &Address, all: &[&PostConditionV1]) -> Result<bool, PlanError> {
        let mut allowed_mints = Vec::new();
        let mut sol_allowed = u128::from(self.payer_allowance(from));

        for condition in all {
            let check = condition.decode()?;
            let unbounded = check.outflow().map(|outflow| Holding { owner: outflow.owner, mint: outflow.mint });
            let Some(holding) = unbounded.or(check.closes()) else { continue };

            if self.values.address(holding.owner)? != *from {
                continue;
            }

            let mint = self.values.address(holding.mint)?;

            if let Some(outflow) = check.outflow().filter(|_| mint == Address::default()) {
                sol_allowed = sol_allowed.saturating_add(self.values.bound(outflow.amount)?);
            }

            allowed_mints.push(mint);
        }

        let lamports_hold = u128::from(self.sol_loss(from)?) <= sol_allowed;
        let tokens_hold = self
            .token_accounts_of(from)
            .filter(|mint| !allowed_mints.contains(mint))
            .all(|mint| self.token_change(from, &mint) >= 0);

        Ok(lamports_hold && tokens_hold)
    }

    /// Each token account of `from` of `mint` before the span is closed after it, at least one
    /// existed, and `from` gains back their lamports, less what it pays as a payer.
    fn closes(&self, from: &Address, mint: &Address) -> bool {
        let closing: Vec<&Snapshot> = self
            .snapshots
            .iter()
            .filter(|snapshot| {
                token_identity(&snapshot.before).is_some_and(|token| token.authority == *from && token.mint == *mint)
            })
            .collect();
        let reclaimed = closing.iter().fold(0u64, |sum, snapshot| sum.saturating_add(snapshot.before.lamports));
        let gain = self.snapshot(from).map_or(0, |snapshot| {
            i128::from(snapshot.after.lamports).saturating_sub(i128::from(snapshot.before.lamports))
        });
        let wanted = i128::from(reclaimed).saturating_sub(i128::from(self.payer_allowance(from)));

        !closing.is_empty() && closing.iter().all(|snapshot| closed(&snapshot.after)) && gain >= wanted
    }

    fn invokes_only(&self, programs: Range<ImplementationAddresses>) -> Result<bool, PlanError> {
        let allowed = self.values.recipe.implementation().resolve(programs)?;

        Ok(self.instructions.iter().all(|instruction| allowed.contains(&instruction.program)))
    }

    /// The SOL that the outflow postconditions let `from` send, in lamports. Every postcondition
    /// holds at once, so the tightest bound applies. A bound above `u64::MAX` bounds nothing.
    fn sol_outflow(&self, from: &Address) -> Result<u64, PlanError> {
        let conditions = self.conditions()?;
        let bounds = conditions
            .iter()
            .map(|condition| {
                let Some(outflow) = condition.decode()?.outflow() else { return Ok(None) };
                let names_sol = self.values.address(outflow.owner)? == *from
                    && self.values.address(outflow.mint)? == Address::default();

                match names_sol {
                    false => Ok(None),
                    true => Ok(Some(u64::try_from(self.values.bound(outflow.amount)?).unwrap_or(u64::MAX))),
                }
            })
            .collect::<Result<Vec<Option<u64>>, PlanError>>()?;

        Ok(bounds.into_iter().flatten().min().unwrap_or(0))
    }

    fn payer_allowance(&self, address: &Address) -> u64 {
        let payers = self.values.recipe.payers();
        let fee = if address == payers.fee { self.fee } else { 0 };
        let rent = if address == payers.rent { self.funded_rent() } else { 0 };

        fee.saturating_add(rent)
    }

    /// The rent of the accounts that the rent payer funds: every lamport that lands in an account
    /// that an instruction naming the rent payer creates or grows, and the top-up of a result
    /// account. An account that another instruction creates credits no payer (F33).
    fn funded_rent(&self) -> u64 {
        self.funded().map(Snapshot::landed_in_created_or_grown).fold(self.result_top_up, u64::saturating_add)
    }

    /// The accounts that an instruction naming the rent payer names.
    fn funded(&self) -> impl Iterator<Item = &Snapshot> {
        let rent_payer = self.values.recipe.payers().rent;
        let names_the_rent_payer =
            |instruction: &&Instruction| instruction.accounts.iter().any(|meta| meta.address == *rent_payer);
        let funding: Vec<&Instruction> = self.instructions.iter().filter(names_the_rent_payer).collect();

        self.snapshots.iter().filter(move |snapshot| {
            funding.iter().any(|instruction| instruction.accounts.iter().any(|meta| meta.address == snapshot.address))
        })
    }

    /// The spare rent that the funded accounts used in the simulation.
    fn spare_spent(&self) -> u64 {
        let Some(rent) = &self.rent else { return 0 };

        self.funded().map(|snapshot| snapshot.spare_spent(rent)).fold(0, u64::saturating_add)
    }

    /// What the rent payer can spend on rent onchain: the funded accounts' rent, but no more than it
    /// loses in the simulation less its fee, because another signer can fund a new account. The
    /// lamports that a `closes` returns to it count as spent, as the guards count them. So does the
    /// spare rent that a grown account used, which anyone can take before the call lands.
    pub(crate) fn rent_cap(&self) -> u64 {
        let rent_payer = self.values.recipe.payers().rent;
        let fee = if rent_payer == self.values.recipe.payers().fee { self.fee } else { 0 };
        let rent_payer_spend =
            self.lamport_loss(rent_payer).saturating_add(self.closed_to(rent_payer)).saturating_sub(fee);
        let spare = self.spare_spent();

        self.funded_rent().saturating_add(spare).min(rent_payer_spend.saturating_add(spare))
    }

    /// The lamports before the transaction of the token accounts of `owner` that a `closes`
    /// postcondition closes and that end with none.
    fn closed_to(&self, owner: &Address) -> u64 {
        let Ok(conditions) = self.values.recipe.conditions(self.outputs) else { return 0 };
        let closed_mints: Vec<Address> = conditions
            .filter_map(|condition| condition.ok()?.closes())
            .filter(|closed| closed.owner == owner)
            .map(|closed| *closed.mint)
            .collect();
        let closed = |snapshot: &&Snapshot| {
            snapshot.after.lamports == 0
                && token_identity(&snapshot.before)
                    .is_some_and(|token| token.authority == *owner && closed_mints.contains(&token.mint))
        };

        self.snapshots.iter().filter(closed).map(|snapshot| snapshot.before.lamports).fold(0, u64::saturating_add)
    }

    /// What `address` loses of its SOL: its own lamports, and the SOL of each account whose lamports
    /// it can withdraw or close, other than a token account that a `closes` names. `execute`
    /// bounds the same sum.
    fn sol_loss(&self, address: &Address) -> Result<u64, PlanError> {
        let closes = self.closes_conditions();
        let named_by_closes = |account: &Account| {
            token_identity(account)
                .is_some_and(|token| closes.contains(&Holding { owner: &token.authority, mint: &token.mint }))
        };
        let others = self.snapshots.iter().filter(|snapshot| snapshot.address != *address).try_fold(
            0i128,
            |change, snapshot| {
                let before = guarded(&snapshot.address, &snapshot.before);
                let controller = sol_controller(&before, &self.account_kinds).map_err(PlanError::Guard)?;

                if controller != Some(*address) || named_by_closes(&snapshot.before) {
                    return Ok::<_, PlanError>(change);
                }

                let after = guarded(&snapshot.address, &snapshot.after);

                Ok(change.saturating_add(i128::from(sol_held(&after))).saturating_sub(i128::from(sol_held(&before))))
            },
        )?;
        let own = self.snapshot(address).map_or(0, |snapshot| {
            i128::from(snapshot.after.lamports).saturating_sub(i128::from(snapshot.before.lamports))
        });

        Ok(u64::try_from(own.saturating_add(others).saturating_neg()).unwrap_or(0))
    }

    /// The owner and the mint of each `closes`.
    fn closes_conditions(&self) -> Vec<Holding<&Address>> {
        let Ok(conditions) = self.values.recipe.conditions(self.outputs) else { return Vec::new() };

        conditions.filter_map(|condition| condition.ok()?.closes()).collect()
    }

    fn lamport_loss(&self, address: &Address) -> u64 {
        self.snapshot(address).map_or(0, |snapshot| snapshot.before.lamports.saturating_sub(snapshot.after.lamports))
    }

    /// The change in what token accounts of `authority` hold of `mint`, after less before.
    fn token_change(&self, authority: &Address, mint: &Address) -> i128 {
        let held = |account: &Account| {
            token_account(account)
                .filter(|token| {
                    token.identity().is_some_and(|identity| identity.authority == *authority && identity.mint == *mint)
                })
                .and_then(TokenAccount::balance)
                .map_or(0, i128::from)
        };

        self.snapshots.iter().fold(0i128, |change, snapshot| {
            change.saturating_add(held(&snapshot.after)).saturating_sub(held(&snapshot.before))
        })
    }

    /// The mints that token accounts of `authority` hold before the transaction.
    fn token_accounts_of<'s>(&'s self, authority: &'s Address) -> impl Iterator<Item = Address> + 's {
        self.snapshots
            .iter()
            .filter_map(|snapshot| token_identity(&snapshot.before))
            .filter(move |token| token.authority == *authority)
            .map(|token| token.mint)
    }

    fn snapshot(&self, address: &Address) -> Option<&Snapshot> {
        self.snapshots.iter().find(|snapshot| snapshot.address == *address)
    }
}

#[cfg(test)]
mod tests {
    use intents_engine::{Payers, Recipe};
    use intents_spec::AccountRole;

    use super::*;
    use crate::instruction::AccountMeta;
    use intents_render::REMOTE_BUILD;

    use crate::test_support::{account, Compiled, PAYER};

    const FROM: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const TO: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
    const MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    /// The program of the created account and the owner of the declared kind.
    const PROGRAM: &str = "Stake11111111111111111111111111111111111111";

    /// The SPL Token transfer with `declarations` before its postconditions.
    fn declared(declarations: &str) -> Compiled {
        let source = include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json")
            .replace("\n  \"postConditions\": [", &format!("\n  {declarations},\n  \"postConditions\": ["));

        Compiled::compile(&source, include_str!("../../../../fixtures/intents/spl-token-transfer.json"))
    }

    fn recipe<'c>(compiled: &'c Compiled, payer: &'c Address) -> Recipe<'c> {
        let payers = Payers { fee: payer, rent: payer };

        Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers).unwrap()
    }

    /// An instruction of `PROGRAM` that creates `TO`, and names the rent payer at account 1 when
    /// `with_payer` holds.
    fn creates_to(with_payer: bool) -> Instruction {
        let meta = |address, role| AccountMeta { address, role };
        let payer = meta(account(PAYER), AccountRole::WritableSigner);

        Instruction {
            program: account(PROGRAM),
            accounts: [meta(account(TO), AccountRole::Writable)]
                .into_iter()
                .chain(with_payer.then_some(payer))
                .collect(),
            data: vec![7],
        }
    }

    /// `TO`, which the instruction creates with `lamports` and `len` bytes, and the rent payer, which
    /// pays them and the fee.
    fn created(lamports: u64, len: usize) -> [Snapshot; 2] {
        let new = Account { owner: account(PROGRAM), lamports, data: vec![1; len] };

        [
            Snapshot { address: account(TO), before: Account::default(), after: new },
            Snapshot {
                address: account(PAYER),
                before: Account { lamports: 10_000_000, ..Account::default() },
                after: Account { lamports: 9_995_000u64.saturating_sub(lamports), ..Account::default() },
            },
        ]
    }

    /// The rent payer may stand at any account. Every lamport of an account that its instruction
    /// creates counts as rent, so the rent cap is what the payer spends.
    #[test]
    fn the_lamports_of_an_account_that_the_rent_payers_instruction_creates_are_rent() {
        let compiled = Compiled::spl_transfer();
        let payer = account(PAYER);
        let recipe = recipe(&compiled, &payer);
        let check = |instruction: Instruction, lamports: u64| {
            let (instructions, snapshots) = ([instruction], created(lamports, 100));
            let verification = Verification::new(&recipe, &[], &snapshots, &instructions, 5_000).unwrap();

            verification.check_payers().map(|()| verification.rent_cap())
        };

        assert_eq!(check(creates_to(true), 2_000_000), Ok(2_000_000));
        assert_eq!(check(creates_to(true), 3_000_000), Ok(3_000_000));

        let snapshots = created(890_880, 0);
        let instructions = [creates_to(true)];
        let verification = Verification::new(&recipe, &[], &snapshots, &instructions, 5_000).unwrap();
        assert_eq!(verification.rent_cap(), 890_880, "an account of no data that a program owns is created");
        assert!(
            check(creates_to(false), 2_000_000).is_err_and(|error| error.to_string().contains("loses")),
            "an account that another instruction creates credits no payer"
        );
    }

    /// A grown account can hold spare rent, which pays part of its growth in the simulation. Anyone
    /// can take the spare before the call lands, so the rent cap is the whole growth.
    #[test]
    fn the_rent_cap_of_a_grown_account_ignores_its_spare_rent() {
        let compiled = Compiled::spl_transfer();
        let payer = account(PAYER);
        let recipe = recipe(&compiled, &payer);
        let minimum = |len: u64| intents_engine::Rent::HIGHEST.exempt_minimum(len).unwrap();
        let (growth, spare) = (minimum(300) - minimum(100), 400_000);
        let counter = |lamports: u64, len: usize| Account { owner: account(PROGRAM), lamports, data: vec![1; len] };
        let paid = growth - spare;
        let snapshots = [
            Snapshot {
                address: account(TO),
                before: counter(minimum(100) + spare, 100),
                after: counter(minimum(300), 300),
            },
            Snapshot {
                address: account(PAYER),
                before: Account { lamports: 10_000_000, ..Account::default() },
                after: Account { lamports: 9_995_000 - paid, ..Account::default() },
            },
        ];
        let instructions = [creates_to(true)];
        let verification = Verification::new(&recipe, &[], &snapshots, &instructions, 5_000).unwrap();

        assert_eq!(verification.rent_cap(), paid);
        let priced = verification.with_rent(intents_engine::Rent::HIGHEST);
        assert_eq!(priced.check_payers(), Ok(()));
        assert_eq!(priced.rent_cap(), growth);
    }

    /// The payer is no signer input, so it loses no token, and it may gain one.
    #[test]
    fn a_payer_that_is_no_signer_input_loses_no_token() {
        let compiled = Compiled::spl_transfer();
        let payer = account(PAYER);
        let recipe = recipe(&compiled, &payer);
        let holding = |amount: u64| Account {
            owner: intents_engine::token::TOKEN_PROGRAM,
            lamports: 1,
            data: [&account(MINT).0[..], &payer.0, &amount.to_le_bytes(), &[0; 93]].concat(),
        };
        let check = |after: u64| {
            let snapshots = [Snapshot { address: account(TO), before: holding(5), after: holding(after) }];

            Verification::new(&recipe, &[], &snapshots, &[], 0).unwrap().check_payers()
        };

        assert_eq!(check(6), Ok(()));
        assert!(check(4).is_err_and(|error| error.to_string().contains("loses a token")));
    }

    #[test]
    fn simulation_preserves_a_signers_existing_delegate_allowance() {
        let compiled = Compiled::spl_transfer();
        let payer = account(PAYER);
        let recipe = recipe(&compiled, &payer);
        let holding = |allowance: u64| Account {
            owner: intents_engine::token::TOKEN_PROGRAM,
            lamports: 1,
            data: [
                &account(MINT).0[..],
                &account(FROM).0,
                &100u64.to_le_bytes(),
                &1u32.to_le_bytes(),
                &account(TO).0,
                &[0; 13],
                &allowance.to_le_bytes(),
                &[0; 36],
            ]
            .concat(),
        };

        for allowance in [49, 50, 51] {
            let snapshots = [Snapshot { address: account(TO), before: holding(50), after: holding(allowance) }];
            let verification = Verification::new(&recipe, &[], &snapshots, &[], 0).unwrap();

            assert_eq!(verification.check_kept_authorities().is_ok(), allowance <= 50);
        }
    }

    fn vault(authority: &str) -> Account {
        Account { owner: account(PROGRAM), lamports: 1, data: [&[0xaa][..], &account(authority).0, &[7; 8]].concat() }
    }

    fn kind_snapshot(address: &str, before: &str, after: &str) -> Snapshot {
        Snapshot { address: account(address), before: vault(before), after: vault(after) }
    }

    const KINDS: &str = r#""accountKinds": [{ "name": "test vault", "owner": "Stake11111111111111111111111111111111111111", "discriminator": "aa", "authorities": [{ "offset": "1" }] }]"#;

    /// Rule 3 keeps a declared authority that a signer input holds.
    #[test]
    fn a_declared_authority_of_a_signer_does_not_change() {
        let compiled = declared(KINDS);
        let payer = account(PAYER);
        let recipe = recipe(&compiled, &payer);
        let check = |snapshot: Snapshot| {
            let snapshots = [snapshot];
            Verification::new(&recipe, &[], &snapshots, &[], 5_000).unwrap().check_signer_authorities()
        };

        assert_eq!(check(kind_snapshot(TO, FROM, FROM)), Ok(()));
        assert!(check(kind_snapshot(TO, FROM, MINT)).is_err());
        assert_eq!(check(kind_snapshot(TO, MINT, FROM)), Ok(()), "another owner's authority may change");
    }

    /// The sender pays the rent here, so each sentence about its SOL names the rent.
    #[test]
    fn the_guarantees_name_the_rent_and_the_programs_that_the_intent_calls() {
        let programs = r#"{ "invokesOnly": ["11111111111111111111111111111111", "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"] },"#;
        let source =
            include_str!("../../../../definitions/solana.org/compiled/implementations/system/token/transfer.json")
                .replace("\n  \"postConditions\": [", &format!("\n  \"postConditions\": [{programs}"));
        let compiled = Compiled::compile(&source, crate::test_support::SYSTEM_TRANSFER);
        let from = account(FROM);

        let guarantees = Values::new(&recipe(&compiled, &from), &NoAccounts).guarantees().unwrap();

        assert_eq!(
            guarantees,
            [
                format!("At most 0.25 SOL leaves {FROM}, plus account rent"),
                format!(
                    "No other SOL or token leaves {FROM}, nor SOL from an account that it can withdraw or close, except account rent, and its token accounts keep their owner and close authority without granting any new or larger delegation"
                ),
                "The intent's top-level instructions call only the System program and the Associated Token program"
                    .to_owned(),
                format!("At least 0.25 SOL arrives in {TO}"),
            ]
        );
    }

    /// The SOL transfer with the test vault kind. A remote build names an endpoint and the programs
    /// that it may call in place of the recipe.
    fn sol_transfer(remote: bool) -> Compiled {
        let source =
            include_str!("../../../../definitions/solana.org/compiled/implementations/system/token/transfer.json");
        let (head, rest) = source.split_once("  \"recipe\": {").unwrap();
        let (_, tail) = rest.split_once("  \"postConditions\": [").unwrap();
        let source = match remote {
            true => format!(
                r#"{head}  "recipe": {{ "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" }},
  {KINDS},
  "postConditions": [{{ "invokesOnly": ["11111111111111111111111111111111"] }},{tail}"#
            ),
            false => source.replace("\n  \"postConditions\": [", &format!("\n  {KINDS},\n  \"postConditions\": [")),
        };

        Compiled::compile(&source, crate::test_support::SYSTEM_TRANSFER)
    }

    /// The sentence of `noOtherOutflows` for the sender, which counts accounts by kind.
    fn kind_sentences(remote: bool) -> Vec<String> {
        let compiled = sol_transfer(remote);
        let from = account(FROM);

        Values::new(&recipe(&compiled, &from), &NoAccounts)
            .guarantees()
            .unwrap()
            .into_iter()
            .filter(|sentence| sentence.starts_with(&format!("No other SOL or token leaves {FROM}")))
            .collect()
    }

    /// A rebuilt recipe keeps its wording. A remote build names only the kinds that the registry
    /// knows, and its list ends with what the guards leave unchecked.
    #[test]
    fn a_remote_builds_guarantees_count_only_known_kinds() {
        let tokens =
            "its token accounts keep their owner and close authority without granting any new or larger delegation";
        let outflows = |known: &str| {
            format!("No other SOL or token leaves {FROM}, nor SOL from an account{known} that it can withdraw or close, except account rent, and {tokens}")
        };

        assert_eq!(kind_sentences(false), [outflows("")]);
        assert_eq!(kind_sentences(true), [outflows(" of a known kind")]);

        let guarantees = |remote| {
            let compiled = sol_transfer(remote);
            let from = account(FROM);

            Values::new(&recipe(&compiled, &from), &NoAccounts).guarantees().unwrap()
        };
        let remote = guarantees(true);

        assert_eq!(remote.last().map(String::as_str), Some(REMOTE_BUILD));
        assert_eq!(remote.iter().filter(|sentence| *sentence == REMOTE_BUILD).count(), 1);
        assert!(!guarantees(false).iter().any(|sentence| sentence == REMOTE_BUILD));
    }
}
