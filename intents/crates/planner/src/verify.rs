//! Checks the simulation of the final transaction against each postcondition and the payer rules
//! of `DESIGN.md`, section 4.5. Each check compares an account before the transaction with the
//! same account after it.

use sdp_intents_engine::{Condition as EngineCondition, NoAccounts, Recipe};
use sdp_intents_spec::wire::{PostConditionV1, RangeV1};
use sdp_intents_spec::{Address, CheckKind, RecipeKind, SpecError, ValueRef};

use crate::remote::signer_inputs;
use crate::{Account, Instruction, PlanError};
use sdp_intents_engine::payers::{declared_prefund, is_funder_slot, system_funding, FunderSlot, SystemCall};
use sdp_intents_engine::token::{TokenAccount, TokenIdentity};
use sdp_intents_engine::{DeclaredKind, Rent};
use sdp_intents_guards::{
    declared_authorities_hold, sol_controllers, sol_held, span_signers, Guard, GuardError, GuardedAccount,
    KeptAuthorities, Meta,
};
use sdp_intents_render::{Table, Values};

/// The rent-exempt minimum of `len` bytes at the cluster's rent. A length past `u64` is no account.
fn exempt_minimum(rent: &Rent, len: usize) -> u64 {
    u64::try_from(len).ok().and_then(|len| rent.exempt_minimum(len)).unwrap_or(u64::MAX)
}

/// An account of the transaction before and after it. An account that does not exist has no
/// lamports and no data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) address: Address,
    pub(crate) before: Account,
    pub(crate) after: Account,
}

impl Snapshot {
    /// The rent that the account's creation or growth took. An account that held only lamports
    /// before, such as an address that someone funded, and that the transaction allocates, is new:
    /// its old lamports are no rent of any data. An account that ends a System account with no data
    /// took no rent.
    fn funded_rent(&self, rent: &Rent) -> u64 {
        let minimum_of = |len: usize| exempt_minimum(rent, len);
        let gained = self.after.lamports.saturating_sub(self.before.lamports);
        let allocated = self.before.data.is_empty() && !self.after.data.is_empty();
        let plain_system = self.after.owner == Address::default() && self.after.data.is_empty();
        let minimum = match self.before.lamports {
            _ if plain_system => 0,
            0 => minimum_of(self.after.data.len()),
            _ if allocated => minimum_of(self.after.data.len()),
            _ if self.after.data.len() > self.before.data.len() => {
                minimum_of(self.after.data.len()).saturating_sub(minimum_of(self.before.data.len()))
            }
            _ => 0,
        };

        gained.min(minimum)
    }

    /// The lamports that a new account holds above the rent that it took.
    fn prefunded(&self, rent: &Rent) -> u64 {
        let created = self.before.data.is_empty() && !self.after.data.is_empty();
        let gained = self.after.lamports.saturating_sub(self.before.lamports);

        match created {
            true => gained.saturating_sub(self.funded_rent(rent)),
            false => 0,
        }
    }
}

fn closed(account: &Account) -> bool {
    account.lamports == 0 || (account.owner == Address::default() && account.data.is_empty())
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

fn guarded(address: Address, account: &Account) -> GuardedAccount<'_> {
    GuardedAccount { address, owner: account.owner, lamports: account.lamports, data: &account.data }
}

/// Verification reads accounts from the snapshots, never through the chain. The values that it
/// reads are addresses and amounts, which need no account data.
pub(crate) struct Verification<'v, 'a> {
    values: Values<'v, 'a, NoAccounts>,
    snapshots: &'v [Snapshot],
    instructions: &'v [Instruction],
    fee: u64,
    /// The interface requires these signers and the postconditions guard them, so a payer that is
    /// one may sit anywhere and fund an account in any instruction.
    signer_inputs: Vec<Address>,
    funder_slots: Vec<FunderSlot<'a>>,
    account_kinds: Vec<DeclaredKind<'a>>,
    rent: Rent,
}

/// The instructions where a payer funds new accounts.
struct PayerFunding<'v> {
    funding: Vec<&'v Instruction>,
    prefunding: Vec<&'v Instruction>,
    prefund_lamports: u64,
}

/// One postcondition, with the document whose addresses and text it names.
struct Condition<'r> {
    check: &'r PostConditionV1,
    table: Table,
}

impl<'v, 'a> Verification<'v, 'a> {
    pub(crate) fn new(
        recipe: &'v Recipe<'a>,
        outputs: &'v [u8],
        snapshots: &'v [Snapshot],
        instructions: &'v [Instruction],
        fee: u64,
        rent: Rent,
    ) -> Result<Self, PlanError> {
        let values = Values { outputs, ..Values::new(recipe, &NoAccounts) };
        let funder_slots = recipe.funder_slots().collect::<Result<_, _>>()?;
        let account_kinds = recipe.account_kinds().collect::<Result<_, _>>()?;

        Ok(Self {
            values,
            snapshots,
            instructions,
            fee,
            signer_inputs: signer_inputs(recipe)?,
            funder_slots,
            account_kinds,
            rent,
        })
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

    /// The fee payer loses at most the fee, the rent of the accounts that it funds, and the SOL that
    /// an outflow postcondition lets it send, and an instruction names a payer only in a funder slot
    /// (`sdp_intents_engine::payers`) that the implementation declares or that System or the
    /// associated token account program has. A payer that is also a signer input can be named
    /// anywhere, because the interface requires that signer, and the postconditions guard it.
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

        let guarded_payers: Vec<Address> =
            [fee_payer, rent_payer].into_iter().filter(|payer| !self.signer_inputs.contains(payer)).collect();
        let outside_a_funder_slot = |(position, instruction): (usize, &Instruction)| {
            instruction.accounts.iter().enumerate().any(|(index, meta)| {
                guarded_payers.contains(&meta.address)
                    && !(is_funder_slot(&self.funder_slots, &instruction.program, &instruction.data, index)
                        && self.funds_rent_only(position))
            })
        };

        // `verify_intent` holds the payers of every span that it compares to funder slots. A provider
        // signs a remote transaction, and a flow or a read builds nothing.
        let compared_span = match self.values.recipe.implementation().recipe()? {
            RecipeKind::Static | RecipeKind::Program | RecipeKind::Remote | RecipeKind::Shielded => true,
            RecipeKind::RemoteTransaction | RecipeKind::Flow | RecipeKind::Read | RecipeKind::RemoteOutputs => false,
        };

        if compared_span && self.instructions.iter().enumerate().any(outside_a_funder_slot) {
            return Err(PlanError::CheckFailed("an instruction names a payer outside a funder slot".into()));
        }

        Ok(())
    }

    /// Whether the instruction at `position` spends at most the rent of what it funds. Another
    /// program than System sets the lamports of what it creates itself.
    fn funds_rent_only(&self, position: usize) -> bool {
        let addresses =
            |instruction: &Instruction| instruction.accounts.iter().map(|meta| meta.address).collect::<Vec<_>>();
        let system = |instruction: &&Instruction| instruction.program == Address::default();

        let Some(instruction) = self.instructions.get(position).filter(system) else { return true };
        let next = position.checked_add(1).and_then(|next| self.instructions.get(next)).filter(system);
        let (accounts, next_accounts) = (addresses(instruction), next.map(addresses).unwrap_or_default());
        let call = SystemCall { data: &instruction.data, accounts: &accounts };
        let next_call = next.map(|next| SystemCall { data: &next.data, accounts: &next_accounts });

        system_funding(call, next_call).is_some_and(|funding| {
            usize::try_from(funding.space).is_ok_and(|space| funding.lamports <= exempt_minimum(&self.rent, space))
        })
    }

    fn check_signer_authorities(&self) -> Result<(), PlanError> {
        let conditions = self.conditions()?;
        let passed = self.passed_authorities(&conditions)?;

        if !self.declared_authorities_hold(&passed)? {
            return Err(PlanError::CheckFailed(
                "an authority that a signer holds in an account of a declared kind changes".into(),
            ));
        }

        Ok(())
    }

    /// The guards of rule 3 that `assert_intent` evaluates, with the same evaluator: the authorities
    /// of each native kind, the supply of each mint of a signer, and the accounts that held nothing.
    fn check_kept_authorities(&self) -> Result<(), PlanError> {
        let named = self.instructions.iter().flat_map(|instruction| {
            instruction.accounts.iter().map(|meta| Meta { address: meta.address, role: meta.role })
        });
        let signers = span_signers(named, self.values.recipe.payers().fee);
        let before: Vec<GuardedAccount<'_>> =
            self.snapshots.iter().map(|snapshot| guarded(snapshot.address, &snapshot.before)).collect();
        let after: Vec<GuardedAccount<'_>> =
            self.snapshots.iter().map(|snapshot| guarded(snapshot.address, &snapshot.after)).collect();
        let guard = Guard {
            recipe: self.values.recipe,
            outputs: self.values.outputs,
            accounts: &before,
            rent_cap: 0,
            signers: &signers,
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
            | GuardError::BadSnapshot
            | GuardError::ConflictingDelegation
            | GuardError::UnsupportedAccount) => PlanError::Guard(other),
        })
    }

    /// The account and the new key of each `setsAuthority`.
    fn passed_authorities(&self, all: &[Condition<'_>]) -> Result<Vec<(Address, Address)>, PlanError> {
        all.iter()
            .filter(|condition| condition.check.check == u8::from(CheckKind::SetsAuthority))
            .map(|condition| {
                let [account, to, _] = condition.check.args.map(ValueRef::try_from);

                Ok((self.values.address(account?, condition.table)?, self.values.address(to?, condition.table)?))
            })
            .collect()
    }

    /// Whether each declared authority that a signer input holds before the transaction holds after
    /// it: its bytes stay, or it names the key that a `setsAuthority` in `passed` states.
    fn declared_authorities_hold(&self, passed: &[(Address, Address)]) -> Result<bool, PlanError> {
        let kept = KeptAuthorities { owners: &self.signer_inputs, passed };
        let guarded = |snapshot: &Snapshot, account: &'v Account| GuardedAccount {
            address: snapshot.address,
            owner: account.owner,
            lamports: account.lamports,
            data: &account.data,
        };

        self.snapshots.iter().try_fold(true, |hold, snapshot| {
            let (before, after) = (guarded(snapshot, &snapshot.before), guarded(snapshot, &snapshot.after));

            let held = declared_authorities_hold(&self.account_kinds, &kept, &before, &after);

            Ok::<_, PlanError>(hold && held.map_err(PlanError::Guard)?)
        })
    }

    fn conditions(&self) -> Result<Vec<Condition<'_>>, PlanError> {
        let interface = self.values.recipe.interface().post_conditions()?.iter();
        let implementation = self.values.recipe.implementation().post_conditions()?.iter();

        Ok(interface
            .map(|check| Condition { check, table: Table::Interface })
            .chain(implementation.map(|check| Condition { check, table: Table::Implementation }))
            .collect())
    }

    fn holds(&self, condition: &Condition<'_>, all: &[Condition<'_>]) -> Result<bool, PlanError> {
        let [first, second, third] = condition.check.args.map(ValueRef::try_from);
        let address = |value: Result<ValueRef, SpecError>| self.values.address(value?, condition.table);

        match CheckKind::try_from(condition.check.check)? {
            CheckKind::Outflow => {
                let max = self.values.integer(third?)?;

                Ok(self.outflow(&address(first)?, &address(second)?)? <= max)
            }
            CheckKind::Inflow => {
                let min = self.values.integer(third?)?;

                Ok(self.inflow(&address(first)?, &address(second)?) >= min)
            }
            CheckKind::NoOtherOutflows => self.no_other_outflows(&address(first)?, all),
            // The shared snapshot already checks these conditions together.
            CheckKind::NoAuthorityChange | CheckKind::Delegates | CheckKind::NoDelegate => Ok(true),
            CheckKind::InvokesOnly => self.invokes_only(condition.check.programs),
            CheckKind::NoOutflow => Ok(self.outflow(&address(first)?, &address(second)?)? == 0),
            CheckKind::Closes => Ok(self.closes(&address(first)?, &address(second)?)),
            CheckKind::SetsAuthority => self.declared_authorities_hold(&[(address(first)?, address(second)?)]),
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
    fn no_other_outflows(&self, from: &Address, all: &[Condition<'_>]) -> Result<bool, PlanError> {
        let mut allowed_mints = Vec::new();
        let mut sol_allowed = u128::from(self.payer_allowance(from));

        let unbounded = [u8::from(CheckKind::Outflow), u8::from(CheckKind::Closes)];

        for condition in all.iter().filter(|condition| unbounded.contains(&condition.check.check)) {
            let [owner, mint, max] = condition.check.args.map(ValueRef::try_from);

            if self.values.address(owner?, condition.table)? != *from {
                continue;
            }

            let mint = self.values.address(mint?, condition.table)?;

            if mint == Address::default() && condition.check.check == u8::from(CheckKind::Outflow) {
                sol_allowed = sol_allowed.saturating_add(self.values.integer(max?)?);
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

    fn invokes_only(&self, programs: RangeV1) -> Result<bool, PlanError> {
        let addresses = self.values.recipe.implementation().addresses()?;
        let start = usize::from(programs.first);
        let allowed =
            addresses.get(start..start.saturating_add(usize::from(programs.count))).ok_or(SpecError::BadIndex)?;

        Ok(self.instructions.iter().all(|instruction| allowed.contains(&instruction.program)))
    }

    /// The SOL that the outflow postconditions let `from` send, in lamports. Every postcondition
    /// holds at once, so the tightest bound applies. A bound above `u64::MAX` bounds nothing.
    fn sol_outflow(&self, from: &Address) -> Result<u64, PlanError> {
        let conditions = self.conditions()?;
        let bounds = conditions
            .iter()
            .filter(|condition| {
                [u8::from(CheckKind::Outflow), u8::from(CheckKind::NoOutflow)].contains(&condition.check.check)
            })
            .map(|condition| {
                let [owner, mint, max] = condition.check.args.map(ValueRef::try_from);
                let names_sol = self.values.address(owner?, condition.table)? == *from
                    && self.values.address(mint?, condition.table)? == Address::default();

                match (names_sol, condition.check.check == u8::from(CheckKind::NoOutflow)) {
                    (false, _) => Ok(None),
                    (true, true) => Ok(Some(0)),
                    (true, false) => Ok(Some(u64::try_from(self.values.integer(max?)?).unwrap_or(u64::MAX))),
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

    /// The rent of the accounts that a payer funds: the new accounts, and the growth of accounts
    /// whose data grew, such as a multisig that adds a member, of each instruction that names a payer
    /// in a funder slot. Each is the rise in the rent-exempt minimum, or the lamports that the account
    /// gained when they are fewer. Lamports above that minimum are a transfer, not rent, except up to
    /// the prefund that the slots of the payer's instructions declare. A payer in no funder slot funds
    /// nothing, unless it is a signer input, so another account's rent credits no payer (F33).
    fn funded_rent(&self) -> u64 {
        let funding = self.payer_funding();
        let in_any = |instructions: &[&Instruction], address: &Address| {
            instructions.iter().any(|instruction| instruction.accounts.iter().any(|meta| meta.address == *address))
        };
        let minimums = self
            .snapshots
            .iter()
            .filter(|snapshot| in_any(&funding.funding, &snapshot.address))
            .map(|snapshot| snapshot.funded_rent(&self.rent))
            .fold(0u64, u64::saturating_add);
        let prefunded = self
            .snapshots
            .iter()
            .filter(|snapshot| in_any(&funding.prefunding, &snapshot.address))
            .map(|snapshot| snapshot.prefunded(&self.rent))
            .fold(0u64, u64::saturating_add);

        minimums.saturating_add(prefunded.min(funding.prefund_lamports))
    }

    /// The instructions that name a payer in a funder slot, and of those, the ones whose slot
    /// declares a prefund, with the sum of those prefunds.
    fn payer_funding(&self) -> PayerFunding<'v> {
        let payers = self.values.recipe.payers();
        let instructions: &'v [Instruction] = self.instructions;
        let slots_of = |instruction: &Instruction| -> Vec<usize> {
            instruction
                .accounts
                .iter()
                .enumerate()
                .filter(|(index, meta)| {
                    (meta.address == *payers.fee || meta.address == *payers.rent)
                        && (self.signer_inputs.contains(&meta.address)
                            || is_funder_slot(&self.funder_slots, &instruction.program, &instruction.data, *index))
                })
                .map(|(index, _)| index)
                .collect()
        };
        let prefund_of = |instruction: &Instruction, slots: &[usize]| {
            let prefund =
                |index: &usize| declared_prefund(&self.funder_slots, &instruction.program, &instruction.data, *index);

            slots.iter().map(prefund).max().unwrap_or(0)
        };
        let funded: Vec<(&'v Instruction, u64)> = instructions
            .iter()
            .filter_map(|instruction| {
                let slots = slots_of(instruction);

                (!slots.is_empty()).then(|| (instruction, prefund_of(instruction, &slots)))
            })
            .collect();

        PayerFunding {
            funding: funded.iter().map(|(instruction, _)| *instruction).collect(),
            prefunding: funded
                .iter()
                .filter(|(_, prefund)| *prefund > 0)
                .map(|(instruction, _)| *instruction)
                .collect(),
            prefund_lamports: funded.iter().map(|(_, prefund)| *prefund).fold(0u64, u64::saturating_add),
        }
    }

    /// What the rent payer can spend on rent onchain: the new accounts' rent, but no more than the
    /// rent payer loses in the simulation less its fee. Another signer, such as the owner, can fund
    /// a new account that a program creates. The lamports of an account that a `closes` returns to
    /// the rent payer count as spent too, because the guards add them to its bound: a transfer of
    /// everything to a new account pays the account's rent and gets the closed account's back.
    pub(crate) fn rent_cap(&self) -> u64 {
        let rent_payer = self.values.recipe.payers().rent;
        let fee = if rent_payer == self.values.recipe.payers().fee { self.fee } else { 0 };
        let rent_payer_spend =
            self.lamport_loss(rent_payer).saturating_add(self.closed_to(rent_payer)).saturating_sub(fee);

        self.funded_rent().min(rent_payer_spend)
    }

    /// The lamports before the transaction of the token accounts of `owner` that a `closes`
    /// postcondition closes and that end with none.
    fn closed_to(&self, owner: &Address) -> u64 {
        let Ok(conditions) = self.values.recipe.conditions(self.values.outputs) else { return 0 };
        let closed_mints: Vec<Address> = conditions
            .filter_map(|condition| match condition {
                Ok(EngineCondition::Closes { from, mint }) if from == *owner => Some(mint),
                Ok(_) | Err(_) => None,
            })
            .collect();
        let closed = |snapshot: &&Snapshot| {
            snapshot.after.lamports == 0
                && token_identity(&snapshot.before)
                    .is_some_and(|token| token.authority == *owner && closed_mints.contains(&token.mint))
        };

        self.snapshots.iter().filter(closed).map(|snapshot| snapshot.before.lamports).fold(0, u64::saturating_add)
    }

    /// What `address` loses of its SOL: its own lamports, and the SOL of each account whose lamports
    /// it can withdraw or close, other than a token account that a `closes` names. `assert_intent`
    /// bounds the same sum.
    fn sol_loss(&self, address: &Address) -> Result<u64, PlanError> {
        let closes = self.closes_conditions();
        let named_by_closes = |account: &Account| {
            token_identity(account).is_some_and(|token| closes.contains(&(token.authority, token.mint)))
        };
        let others = self.snapshots.iter().filter(|snapshot| snapshot.address != *address).try_fold(
            0i128,
            |change, snapshot| {
                let before = guarded(snapshot.address, &snapshot.before);
                let controls = sol_controllers(&before, &self.account_kinds).map_err(PlanError::Guard)?;

                if !controls.contains(address) || named_by_closes(&snapshot.before) {
                    return Ok::<_, PlanError>(change);
                }

                let after = guarded(snapshot.address, &snapshot.after);

                Ok(change.saturating_add(i128::from(sol_held(&after))).saturating_sub(i128::from(sol_held(&before))))
            },
        )?;
        let own = self.snapshot(address).map_or(0, |snapshot| {
            i128::from(snapshot.after.lamports).saturating_sub(i128::from(snapshot.before.lamports))
        });

        Ok(u64::try_from(own.saturating_add(others).saturating_neg()).unwrap_or(0))
    }

    /// The owner and the mint of each `closes`.
    fn closes_conditions(&self) -> Vec<(Address, Address)> {
        let Ok(conditions) = self.values.recipe.conditions(self.values.outputs) else { return Vec::new() };

        conditions
            .filter_map(|condition| match condition {
                Ok(EngineCondition::Closes { from, mint }) => Some((from, mint)),
                Ok(_) | Err(_) => None,
            })
            .collect()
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
    use sdp_intents_engine::{Payers, Recipe};
    use sdp_intents_spec::AccountRole;

    use super::*;
    use crate::instruction::AccountMeta;
    use sdp_intents_render::REMOTE_BUILD;

    use crate::test_support::{account, Compiled, PAYER};

    const FROM: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const TO: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
    const MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    /// The program of the declared slot and the owner of the declared kind.
    const PROGRAM: &str = "Stake11111111111111111111111111111111111111";

    /// The SPL Token transfer with `declarations` before its postconditions, and `condition` first
    /// among them.
    fn declared(declarations: &str, condition: &str) -> Compiled {
        let source = include_str!("../../../definitions/chewing.glass/implementations/splToken/transfer.json")
            .replace(r#""sdp-intents@1.8""#, r#""sdp-intents@1.9""#)
            .replace("\n  \"postConditions\": [", &format!("\n  {declarations},\n  \"postConditions\": [{condition}"));

        Compiled::compile(&source, include_str!("../../../fixtures/intents/spl-token-transfer.json"))
    }

    fn recipe<'c>(compiled: &'c Compiled, payer: &'c Address) -> Recipe<'c> {
        let payers = Payers { fee: payer, rent: payer };

        Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers).unwrap()
    }

    /// An instruction of `PROGRAM` that names the rent payer at account 1, with data `[7]`.
    fn names_the_payer() -> Instruction {
        let meta = |address, role| AccountMeta { address, role };

        Instruction {
            program: account(PROGRAM),
            accounts: vec![meta(account(TO), AccountRole::Writable), meta(account(PAYER), AccountRole::WritableSigner)],
            data: vec![7],
        }
    }

    /// A payer stands only in a slot that the implementation declares, or that System or the
    /// associated token account program has.
    #[test]
    fn a_declared_funder_slot_holds_the_payer_and_an_undeclared_one_does_not() {
        let slot = format!(r#""funderSlots": [{{ "program": "{PROGRAM}", "dataPrefix": "07", "account": "1" }}]"#);
        let other_slot =
            format!(r#""funderSlots": [{{ "program": "{PROGRAM}", "dataPrefix": "07", "account": "0" }}]"#);
        let instructions = [names_the_payer()];
        let payer = account(PAYER);
        let check = |compiled: &Compiled| {
            let recipe = recipe(compiled, &payer);
            Verification::new(&recipe, &[], &[], &instructions, 5_000, Rent::HIGHEST).unwrap().check_payers()
        };

        assert_eq!(check(&declared(&slot, "")), Ok(()));
        assert!(check(&Compiled::spl_transfer()).is_err_and(|error| error.to_string().contains("funder slot")));
        assert!(check(&declared(&other_slot, "")).is_err(), "a slot names one account");
    }

    /// An account that the declared slot's instruction creates with `lamports`, and its rent payer.
    fn created(lamports: u64) -> [Snapshot; 2] {
        let new = Account { owner: account(PROGRAM), lamports, data: vec![1; 100] };

        [
            Snapshot { address: account(TO), before: Account::default(), after: new },
            Snapshot {
                address: account(PAYER),
                before: Account { lamports: 10_000_000, ..Account::default() },
                after: Account { lamports: 9_995_000u64.saturating_sub(lamports), ..Account::default() },
            },
        ]
    }

    /// A slot's prefund counts as rent up to its bound. Lamports past it are a transfer.
    #[test]
    fn a_declared_prefund_counts_as_rent_up_to_its_bound() {
        let slot = |prefund: &str| {
            format!(r#""funderSlots": [{{ "program": "{PROGRAM}", "dataPrefix": "07", "account": "1"{prefund} }}]"#)
        };
        let instructions = [names_the_payer()];
        let payer = account(PAYER);
        let minimum = Rent::HIGHEST.exempt_minimum(100).unwrap();
        let check = |compiled: &Compiled, lamports: u64| {
            let recipe = recipe(compiled, &payer);
            let snapshots = created(lamports);
            let verification =
                Verification::new(&recipe, &[], &snapshots, &instructions, 5_000, Rent::HIGHEST).unwrap();

            verification.check_payers().map(|()| verification.rent_cap())
        };
        let prefunded = declared(&slot(r#", "prefund": { "maxLamports": "1000" }"#), "");

        assert_eq!(check(&declared(&slot(""), ""), minimum), Ok(minimum));
        assert!(check(&declared(&slot(""), ""), minimum.saturating_add(1)).is_err(), "no prefund is declared");
        assert_eq!(check(&prefunded, minimum.saturating_add(1_000)), Ok(minimum.saturating_add(1_000)));
        assert!(check(&prefunded, minimum.saturating_add(1_001)).is_err(), "the prefund is bounded");
    }

    #[test]
    fn simulation_preserves_a_signers_existing_delegate_allowance() {
        let compiled = Compiled::spl_transfer();
        let payer = account(PAYER);
        let recipe = recipe(&compiled, &payer);
        let holding = |allowance: u64| Account {
            owner: sdp_intents_engine::token::TOKEN_PROGRAM,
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
            let verification = Verification::new(&recipe, &[], &snapshots, &[], 0, Rent::HIGHEST).unwrap();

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
        let compiled = declared(KINDS, "");
        let payer = account(PAYER);
        let recipe = recipe(&compiled, &payer);
        let check = |snapshot: Snapshot| {
            let snapshots = [snapshot];
            Verification::new(&recipe, &[], &snapshots, &[], 5_000, Rent::HIGHEST).unwrap().check_signer_authorities()
        };

        assert_eq!(check(kind_snapshot(TO, FROM, FROM)), Ok(()));
        assert!(check(kind_snapshot(TO, FROM, MINT)).is_err());
        assert_eq!(check(kind_snapshot(TO, MINT, FROM)), Ok(()), "another owner's authority may change");
    }

    /// The sender pays the rent here, so each sentence about its SOL names the rent.
    #[test]
    fn the_guarantees_name_the_rent_and_the_programs_that_the_intent_calls() {
        let programs = r#"{ "invokesOnly": ["11111111111111111111111111111111", "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"] },"#;
        let source = include_str!("../../../definitions/chewing.glass/implementations/system/token/transfer.json")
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

    /// The SOL transfer with the test vault kind, and `conditions` first among its postconditions. A
    /// remote build names an endpoint and the programs that it may call in place of the recipe.
    fn sol_transfer(remote: bool, conditions: &str) -> Compiled {
        let source = include_str!("../../../definitions/chewing.glass/implementations/system/token/transfer.json");
        let (head, rest) = source.split_once("  \"recipe\": {").unwrap();
        let (_, tail) = rest.split_once("  \"postConditions\": [").unwrap();
        let source = match remote {
            true => format!(
                r#"{head}  "recipe": {{ "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" }},
  {KINDS},
  "postConditions": [{{ "invokesOnly": ["11111111111111111111111111111111"] }}, {conditions}{tail}"#
            ),
            false => source
                .replace("\n  \"postConditions\": [", &format!("\n  {KINDS},\n  \"postConditions\": [{conditions}")),
        };

        Compiled::compile(
            &source.replace(r#""sdp-intents@1.8""#, r#""sdp-intents@1.9""#),
            crate::test_support::SYSTEM_TRANSFER,
        )
    }

    /// The sentences of `noOtherOutflows` and `noAuthorityChange` for the sender, which counts
    /// accounts by kind.
    fn kind_sentences(remote: bool, sets: bool) -> Vec<String> {
        let passes = match sets {
            true => r#"{ "setsAuthority": { "account": "{inputs.to}", "to": "{inputs.mint}" } },"#,
            false => "",
        };
        let conditions = format!(r#"{passes}{{ "noAuthorityChange": {{ "account": "{{inputs.from}}" }} }},"#);
        let compiled = sol_transfer(remote, &conditions);
        let from = account(FROM);

        Values::new(&recipe(&compiled, &from), &NoAccounts)
            .guarantees()
            .unwrap()
            .into_iter()
            .filter(|sentence| {
                sentence.starts_with(&format!("No other SOL or token leaves {FROM}"))
                    || sentence.starts_with(&format!("{FROM} keeps"))
            })
            .collect()
    }

    /// A rebuilt recipe keeps its wording. A remote build names only the kinds that the registry
    /// knows, and its list ends with what the guards leave unchecked.
    #[test]
    fn a_remote_builds_guarantees_count_only_known_kinds() {
        let tokens =
            "its token accounts keep their owner and close authority without granting any new or larger delegation";
        let kinds = "mint, stake, nonce, upgrade, lookup table, vote and test vault";
        let outflows = |known: &str| {
            format!("No other SOL or token leaves {FROM}, nor SOL from an account{known} that it can withdraw or close, except account rent, and {tokens}")
        };
        let keeps = |scope: &str| format!("{FROM} keeps its {kinds} authorities{scope}, and {tokens}");

        assert_eq!(kind_sentences(false, false), [outflows(""), keeps("")]);
        assert_eq!(kind_sentences(false, true), [outflows(""), keeps(" that this intent does not pass on")]);
        assert_eq!(kind_sentences(true, false), [outflows(" of a known kind"), keeps(" that the registry knows")]);
        assert_eq!(
            kind_sentences(true, true),
            [outflows(" of a known kind"), keeps(" that the registry knows and that this intent does not pass on")]
        );

        let guarantees = |remote| {
            let compiled = sol_transfer(remote, "");
            let from = account(FROM);

            Values::new(&recipe(&compiled, &from), &NoAccounts).guarantees().unwrap()
        };
        let remote = guarantees(true);

        assert_eq!(remote.last().map(String::as_str), Some(REMOTE_BUILD));
        assert_eq!(remote.iter().filter(|sentence| *sentence == REMOTE_BUILD).count(), 1);
        assert!(!guarantees(false).iter().any(|sentence| sentence == REMOTE_BUILD));
    }

    /// A `setsAuthority` names the change, so the authority must pass to the key that it names.
    #[test]
    fn a_sets_authority_allows_the_change_that_it_names() {
        let sets = r#"{ "setsAuthority": { "account": "{inputs.to}", "to": "{inputs.mint}" } },"#;
        let compiled = declared(KINDS, sets);
        let payer = account(PAYER);
        let recipe = recipe(&compiled, &payer);
        let check = |snapshot: Snapshot| {
            let snapshots = [snapshot];
            let verification = Verification::new(&recipe, &[], &snapshots, &[], 5_000, Rent::HIGHEST).unwrap();
            let conditions = verification.conditions().unwrap();
            let sets = conditions.first().unwrap();

            verification.check_signer_authorities().and_then(|()| verification.holds(sets, &conditions))
        };

        let guarantees = Values::new(&recipe, &NoAccounts).guarantees().unwrap();
        let sentence = format!("Each test vault authority of {TO} that a signer holds passes to {MINT}");
        assert!(guarantees.contains(&sentence), "{guarantees:?}");
        assert_eq!(check(kind_snapshot(TO, FROM, MINT)), Ok(true));
        assert!(check(kind_snapshot(TO, FROM, FROM)).is_err(), "the authority passes");
        assert!(check(kind_snapshot(TO, FROM, PAYER)).is_err(), "the authority passes to the named key only");
    }
}
