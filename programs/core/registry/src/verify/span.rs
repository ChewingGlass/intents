//! The instructions of a step in one shape, whatever builds or supplies them, and the rules over
//! their signers and the fee payer.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::payers::SYSTEM_PROGRAM;
use intents_engine::{Payers, Recipe, ASSOCIATED_TOKEN_PROGRAM};
use intents_guards::{Meta, NamedAccount};
use intents_spec::builder::{IndexedInstruction, IndexedInstructions, PassedAccountIndex};
use intents_spec::chain::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
use intents_spec::{AccountRole, Address as SpecAddress};

use crate::error::RegistryError;
use crate::state::spec_address_ref;
use crate::verify::build::StepBuild;
use crate::verify::registry::ResolvedRecipe;
use crate::verify::{collect_sized, collect_with_capacity, refused};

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
    let parsed = IndexedInstructions::parse(calls).map_err(|_| RegistryError::WrongInstruction)?;

    collect_with_capacity(
        parsed.len(),
        parsed.map(|instruction| Ok(instruction.map_err(|_| RegistryError::WrongInstruction)?)),
    )
}

/// The instructions of `calls`, with each index looked up in `accounts`.
pub fn from_indexed<'d>(calls: &'d [u8], accounts: &[AccountView]) -> Result<Vec<SpanInstruction<'d>>> {
    let view = |index: PassedAccountIndex| index.of(accounts).copied().ok_or(RegistryError::WrongInstruction);
    let instruction = |instruction: IndexedInstruction<'d>| {
        let metas = instruction.accounts.iter().map(|meta| -> Result<SpanAccount> {
            let role = meta.role().map_err(|_| RegistryError::WrongInstruction)?;

            Ok(SpanAccount { key: view(meta.account)?, role })
        });

        Ok(SpanInstruction {
            program: view(instruction.program)?,
            accounts: collect_sized(metas)?,
            data: Cow::Borrowed(instruction.data),
        })
    };

    let parsed = IndexedInstructions::parse(calls).map_err(|_| RegistryError::WrongInstruction)?;

    collect_with_capacity(
        parsed.len(),
        parsed.map(|parsed| instruction(parsed.map_err(|_| RegistryError::WrongInstruction)?)),
    )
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
/// signers and the fee payer. A CPI passes on each signature that the caller has. So a signer
/// outside `allowed` fails, because no postcondition guards that key.
pub fn check(resolved: &ResolvedRecipe<'_>, running: &RunningCalls<'_, '_>, allowed: &[SpecAddress]) -> Result<()> {
    check_programs(resolved.recipe(), running.calls())?;
    require!(signers_allowed(running.calls(), allowed), RegistryError::UnexpectedSigner);

    let payers = resolved.recipe().payers();
    require!(!names_the_fee_payer(running.calls(), payers, resolved.signer_inputs()), RegistryError::FeePayerNamed);

    Ok(())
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

/// Whether an instruction names a fee payer that is neither a signer input nor the rent payer. The
/// guards measure each payer that is no signer input, and rule 5 also keeps such a fee payer out of
/// the span.
fn names_the_fee_payer<A: Addressed>(
    span: &[SpanInstruction<'_, A>],
    payers: Payers<'_>,
    signer_inputs: &[SpecAddress],
) -> bool {
    let fee_only = payers.fee != payers.rent && !signer_inputs.contains(payers.fee);

    fee_only && span.iter().any(|instruction| instruction.names(payers.fee))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::spec_address;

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

    /// Rule 5 keeps a fee payer out of the span unless it pays the rent or is a signer input. The
    /// rent payer may stand at any account.
    #[test]
    fn only_a_fee_payer_that_pays_the_rent_or_signs_an_input_is_named() {
        let writable = |address| Meta { address, role: AccountRole::WritableSigner };
        let span = [instruction(SpecAddress([3; 32]), &[writable(VAULT), writable(PAYER)], &[])];
        let fee_only = Payers { fee: &PAYER, rent: &OTHER };

        assert!(names_the_fee_payer(&span, fee_only, &[]));
        assert!(!names_the_fee_payer(&span, fee_only, &[PAYER]));
        assert!(!names_the_fee_payer(&span, Payers { fee: &PAYER, rent: &PAYER }, &[]));
        assert!(!names_the_fee_payer(&span, Payers { fee: &OTHER, rent: &PAYER }, &[]));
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
