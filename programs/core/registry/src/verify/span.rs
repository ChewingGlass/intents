//! The instructions of a step in one shape, whatever builds or supplies them, and the rules over
//! their signers and payers.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::payers::{is_funder_slot, system_funding, FunderSlot, SystemCall, SYSTEM_PROGRAM};
use intents_engine::{Recipe, ASSOCIATED_TOKEN_PROGRAM};
use intents_guards::{Meta, NamedAccount};
use intents_spec::builder::{IndexedInstruction, IndexedInstructions, PassedAccountIndex};
use intents_spec::chain::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
use intents_spec::{AccountRole, Address as SpecAddress};

use crate::error::RegistryError;
use crate::state::spec_address_ref;
use crate::verify::build::StepBuild;
use crate::verify::refused;
use crate::verify::registry::ResolvedRecipe;

/// The programs that a build with no `invokesOnly` may call besides the implementation's address
/// table.
const ALWAYS_ALLOWED: [SpecAddress; 4] = [SYSTEM_PROGRAM, TOKEN_PROGRAM, TOKEN_2022_PROGRAM, ASSOCIATED_TOKEN_PROGRAM];

/// An account as the span rules read it. A span that runs holds the passed account itself, and a
/// test names an account by its address.
pub trait Addressed: Copy {
    fn spec_address(&self) -> &SpecAddress;
}

impl Addressed for AccountView {
    fn spec_address(&self) -> &SpecAddress {
        spec_address_ref(self.address())
    }
}

impl Addressed for SpecAddress {
    fn spec_address(&self) -> &SpecAddress {
        self
    }
}

/// An account of a span instruction and its role there.
#[derive(Clone, Copy)]
pub struct SpanAccount<A = AccountView> {
    pub key: A,
    pub role: AccountRole,
}

impl<A: Addressed> SpanAccount<A> {
    pub fn meta(&self) -> Meta {
        Meta { address: *self.key.spec_address(), role: self.role }
    }
}

impl<A: Addressed> NamedAccount for SpanAccount<A> {
    fn address(&self) -> &SpecAddress {
        self.key.spec_address()
    }

    fn role(&self) -> AccountRole {
        self.role
    }
}

/// One instruction of a span, with each account that it names and the role of the account. Each
/// source of a span finds an account once, where it knows the account's position.
pub struct SpanInstruction<'d, A = AccountView> {
    pub program: A,
    pub accounts: Vec<SpanAccount<A>>,
    pub data: Cow<'d, [u8]>,
}

impl<A: Addressed> SpanInstruction<'_, A> {
    pub fn names(&self, address: &SpecAddress) -> bool {
        self.accounts.iter().any(|account| account.key.spec_address() == address)
    }

    pub fn into_owned(self) -> SpanInstruction<'static, A> {
        SpanInstruction { program: self.program, accounts: self.accounts, data: Cow::Owned(self.data.into_owned()) }
    }
}

/// The instructions of `calls`, in the `IndexedInstructions` layout.
pub fn indexed(calls: &[u8]) -> Result<Vec<IndexedInstruction<'_>>> {
    let parsed = IndexedInstructions::parse(calls).and_then(Iterator::collect);

    Ok(parsed.map_err(|_| RegistryError::WrongInstruction)?)
}

/// The instructions of `calls`, with each index looked up in `accounts`.
pub fn from_indexed<'d>(calls: &'d [u8], accounts: &[AccountView]) -> Result<Vec<SpanInstruction<'d>>> {
    let view = |index: PassedAccountIndex| index.of(accounts).copied().ok_or(RegistryError::WrongInstruction);

    indexed(calls)?
        .iter()
        .map(|instruction| {
            let metas = instruction.accounts.iter().map(|meta| {
                let role = meta.role().map_err(|_| RegistryError::WrongInstruction)?;

                Ok(SpanAccount { key: view(meta.account)?, role })
            });

            Ok(SpanInstruction {
                program: view(instruction.program)?,
                accounts: metas.collect::<Result<_>>()?,
                data: Cow::Borrowed(instruction.data),
            })
        })
        .collect()
}

/// Each account of the span with its role in the span.
pub fn roles<A: Addressed>(span: &[SpanInstruction<'_, A>]) -> Vec<Meta> {
    let len = span.iter().map(|instruction| instruction.accounts.len()).fold(0, usize::saturating_add);

    span.iter().fold(Vec::with_capacity(len), |mut roles, instruction| {
        roles.extend(instruction.accounts.iter().map(SpanAccount::meta));
        roles
    })
}

/// The calls that run, with the roles that they run with. [`check`] and the guarded write rule
/// of a direct op read only these, so no rule reads a built role that the call does not run with.
pub struct RunningCalls<'s, 'd>(&'s [SpanInstruction<'d>]);

impl<'s, 'd> RunningCalls<'s, 'd> {
    /// `execute` runs each built call with its built roles.
    pub fn executed(built: &'s [SpanInstruction<'d>]) -> Self {
        Self(built)
    }

    /// The supplied calls of a direct op, when each is the built call at its place: the same
    /// program, data and accounts, and each role as `direct_role_matches` allows.
    pub fn compared(
        built: &[SpanInstruction<'_>],
        supplied: &'s [SpanInstruction<'d>],
        authority: &SpecAddress,
    ) -> Option<Self> {
        let same_call = |(built, supplied): (&SpanInstruction<'_>, &SpanInstruction<'_>)| {
            built.program.address() == supplied.program.address()
                && built.data == supplied.data
                && built.accounts.len() == supplied.accounts.len()
                && built
                    .accounts
                    .iter()
                    .zip(&supplied.accounts)
                    .all(|(built, supplied)| direct_role_matches(built.meta(), supplied.meta(), authority))
        };

        (built.len() == supplied.len() && built.iter().zip(supplied).all(same_call)).then_some(Self(supplied))
    }

    pub fn calls(&self) -> &'s [SpanInstruction<'d>] {
        self.0
    }

    pub fn roles(&self) -> Vec<Meta> {
        roles(self.0)
    }
}

/// The supplied account is the built one with the built role, or with more flags at the authority.
/// Vector `Passthrough` takes each flag from the whole transaction, where `Advance` or a relay
/// transfer writes the authority. `proofs.rs` proves that no role drops.
pub(super) fn direct_role_matches(built: Meta, supplied: Meta, authority: &SpecAddress) -> bool {
    let raised = supplied.address == *authority && supplied.role.union(built.role) == supplied.role;

    built.address == supplied.address && (supplied.role == built.role || raised)
}

/// The rules that hold for the instructions of every step and of every direct op: the programs, the
/// signers and the payer slots. A CPI passes on each signature that the caller has. So a signer
/// outside `allowed` fails, because no postcondition guards that key.
pub fn check(resolved: &ResolvedRecipe<'_>, running: &RunningCalls<'_, '_>, allowed: &[SpecAddress]) -> Result<()> {
    check_programs(resolved.recipe(), running.calls())?;
    require!(signers_allowed(running.calls(), allowed), RegistryError::UnexpectedSigner);

    SpanPayers::of(resolved.recipe(), resolved.signer_inputs())?.check_slots(running.calls())
}

/// Every `invokesOnly` of the implementation lists each program that the span calls. An
/// implementation with no list calls only its address table and [`ALWAYS_ALLOWED`]. Supplied
/// instructions need a list, because an endpoint chose them.
fn check_programs(recipe: &Recipe<'_>, span: &[SpanInstruction<'_>]) -> Result<()> {
    let implementation = recipe.implementation();
    let conditions = implementation.implementation_post_conditions().map_err(refused)?;
    let listed = conditions.iter().filter_map(|condition| {
        condition.decode().map(|check| check.invokes_only()).transpose().map(|list| implementation.resolve(list?))
    });
    let lists = listed.collect::<core::result::Result<Vec<_>, _>>().map_err(refused)?;

    let table = implementation.implementation_addresses().map_err(refused)?;
    let rebuilt = StepBuild::of(recipe)?.rebuilt();
    let allowed = |program: &SpecAddress| match lists.as_slice() {
        [] => rebuilt && (table.contains(program) || ALWAYS_ALLOWED.contains(program)),
        lists => lists.iter().all(|list| list.contains(program)),
    };
    require!(
        span.iter().all(|instruction| allowed(instruction.program.spec_address())),
        RegistryError::ProgramNotListed
    );

    Ok(())
}

/// Whether every signer of `named` is in `allowed`.
fn signers_allowed(span: &[SpanInstruction<'_>], allowed: &[SpecAddress]) -> bool {
    let mut signers = span.iter().flat_map(|instruction| &instruction.accounts).filter(|account| account.role.signer());

    signers.all(|account| allowed.contains(account.key.spec_address()))
}

/// The payers that may sit only in a funder slot, and the slots that the approved
/// implementation declares besides System's and the associated token account program's. A payer
/// that is a signer input is never guarded: the interface requires that signer, and the
/// postconditions guard it.
struct SpanPayers<'d> {
    guarded: Vec<SpecAddress>,
    slots: Vec<FunderSlot<'d>>,
}

impl<'d> SpanPayers<'d> {
    fn of(recipe: &Recipe<'d>, signer_inputs: &[SpecAddress]) -> Result<Self> {
        let payers = recipe.payers();
        let guarded = [*payers.fee, *payers.rent].into_iter().filter(|payer| !signer_inputs.contains(payer)).collect();
        let slots = recipe.funder_slots().and_then(Iterator::collect).map_err(refused)?;

        Ok(Self { guarded, slots })
    }

    /// Fails unless each guarded payer sits only in a funder slot, and a System funder slot spends
    /// at most the rent of what it funds (F33). So no instruction of the span can take a payer's
    /// lamports for anything but rent.
    fn check_slots<A: Addressed>(&self, span: &[SpanInstruction<'_, A>]) -> Result<()> {
        for (position, instruction) in span.iter().enumerate() {
            for (index, account) in instruction.accounts.iter().enumerate() {
                if !self.guarded.contains(account.key.spec_address()) {
                    continue;
                }

                let program = instruction.program.spec_address();
                let slot = is_funder_slot(&self.slots, program, &instruction.data, index);
                require!(slot && funds_rent_only(span, position)?, RegistryError::PayerOutsideFunderSlot);
            }
        }

        Ok(())
    }
}

/// Whether the instruction at `position` spends at most the rent of what it funds. Another program
/// than System sets the lamports of what it creates itself. The call after it counts only inside
/// the span.
fn funds_rent_only<A: Addressed>(span: &[SpanInstruction<'_, A>], position: usize) -> Result<bool> {
    let system_call = |position: usize| {
        span.get(position).filter(|instruction| *instruction.program.spec_address() == SYSTEM_PROGRAM)
    };
    let addresses = |instruction: &SpanInstruction<'_, A>| -> Vec<SpecAddress> {
        instruction.accounts.iter().map(|account| *account.key.spec_address()).collect()
    };
    let Some(instruction) = system_call(position) else { return Ok(true) };

    let next = position.checked_add(1).and_then(system_call);
    let accounts = addresses(instruction);
    let next_accounts = next.map(addresses).unwrap_or_default();
    let call = SystemCall { data: &instruction.data, accounts: &accounts };
    let next_call = next.map(|next| SystemCall { data: &next.data, accounts: &next_accounts });

    let Some(funding) = system_funding(call, next_call) else { return Ok(false) };
    let space = usize::try_from(funding.space).map_err(|_| RegistryError::PayerOutsideFunderSlot)?;
    let rent = Rent::get()?.try_minimum_balance(space).map_err(|_| RegistryError::PayerOutsideFunderSlot)?;

    Ok(funding.lamports <= rent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::spec_address;
    use intents_engine::ASSOCIATED_TOKEN_PROGRAM;

    const PAYER: SpecAddress = SpecAddress([1; 32]);
    const VAULT: SpecAddress = SpecAddress([2; 32]);
    const AUTHORITY: SpecAddress = SpecAddress([5; 32]);
    const OTHER: SpecAddress = SpecAddress([6; 32]);

    fn meta(address: SpecAddress, role: AccountRole) -> Meta {
        Meta { address, role }
    }

    fn instruction(
        program: SpecAddress,
        accounts: &[Meta],
        data: &'static [u8],
    ) -> SpanInstruction<'static, SpecAddress> {
        let accounts = accounts.iter().map(|meta| SpanAccount { key: meta.address, role: meta.role }).collect();

        SpanInstruction { program, accounts, data: Cow::Borrowed(data) }
    }

    #[test]
    fn the_always_allowed_programs_are_system_and_the_token_programs() {
        let named = [
            "11111111111111111111111111111111",
            "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
            "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
            "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
        ];
        let addresses = named.map(|text| spec_address(&text.parse::<Address>().unwrap()));

        assert_eq!(ALWAYS_ALLOWED, addresses);
    }

    /// F33 holds over every account of the span: a guarded payer outside a funder slot fails, and
    /// one in the associated token account program's funder slot passes.
    #[test]
    fn a_payer_outside_a_funder_slot_fails() {
        let payers = SpanPayers { guarded: alloc::vec![PAYER], slots: Vec::new() };
        let writable = |address| Meta { address, role: AccountRole::WritableSigner };
        let spends = [instruction(SpecAddress([3; 32]), &[writable(VAULT), writable(PAYER)], &[])];
        let funds = [instruction(ASSOCIATED_TOKEN_PROGRAM, &[writable(PAYER)], &[1])];

        assert!(payers.check_slots(&spends).is_err());
        assert!(payers.check_slots(&funds).is_ok());
    }

    #[test]
    fn check_direct_refuses_a_writable_raise_at_another_address() {
        let built = meta(OTHER, AccountRole::Readonly);

        assert!(!direct_role_matches(built, meta(OTHER, AccountRole::Writable), &AUTHORITY));
        assert!(!direct_role_matches(built, meta(OTHER, AccountRole::WritableSigner), &AUTHORITY));
    }

    /// The signer and writable flags may rise only at the authority, and no role may drop.
    #[test]
    fn only_the_authority_gains_a_flag() {
        let readonly = |address| meta(address, AccountRole::Readonly);
        let writable = |address| meta(address, AccountRole::Writable);
        let signing = |address| meta(address, AccountRole::WritableSigner);

        assert!(direct_role_matches(writable(AUTHORITY), signing(AUTHORITY), &AUTHORITY));
        assert!(direct_role_matches(readonly(AUTHORITY), writable(AUTHORITY), &AUTHORITY));
        assert!(direct_role_matches(meta(AUTHORITY, AccountRole::ReadonlySigner), signing(AUTHORITY), &AUTHORITY));
        assert!(!direct_role_matches(writable(OTHER), signing(OTHER), &AUTHORITY));
        assert!(!direct_role_matches(signing(AUTHORITY), writable(AUTHORITY), &AUTHORITY));
        assert!(!direct_role_matches(writable(OTHER), writable(AUTHORITY), &AUTHORITY));
    }
}
