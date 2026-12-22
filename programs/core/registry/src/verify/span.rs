//! The instructions of a step in one shape, whatever builds or supplies them, and the rules over
//! their signers and payers.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::payers::{is_funder_slot, system_funding, FunderSlot, SystemCall};
use intents_engine::Recipe;
use intents_guards::Meta;
use intents_spec::builder::{IndexedInstruction, IndexedInstructions, PassedAccountIndex};
use intents_spec::Address as SpecAddress;

use crate::error::RegistryError;
use crate::state::spec_address;
use crate::verify::refused;

const SYSTEM_PROGRAM: SpecAddress = SpecAddress([0; 32]);

/// One instruction of a span, with the address and the role of each account.
#[derive(PartialEq, Eq)]
pub struct SpanInstruction<'d> {
    pub program: SpecAddress,
    pub accounts: Vec<Meta>,
    pub data: Cow<'d, [u8]>,
}

impl SpanInstruction<'_> {
    pub fn names(&self, address: &SpecAddress) -> bool {
        self.accounts.iter().any(|meta| meta.address == *address)
    }
}

/// The instructions of `calls`, in the `IndexedInstructions` layout.
pub fn indexed(calls: &[u8]) -> Result<Vec<IndexedInstruction<'_>>> {
    let parsed = IndexedInstructions::parse(calls).and_then(Iterator::collect);

    Ok(parsed.map_err(|_| RegistryError::WrongInstruction)?)
}

/// The instructions of `calls`, with each index looked up in `accounts`.
pub fn from_indexed<'d>(calls: &'d [u8], accounts: &[AccountView]) -> Result<Vec<SpanInstruction<'d>>> {
    let address = |index: PassedAccountIndex| {
        index.of(accounts).map(|view| spec_address(view.address())).ok_or(RegistryError::WrongInstruction)
    };

    indexed(calls)?
        .iter()
        .map(|instruction| {
            let metas = instruction.accounts.iter().map(|meta| {
                let role = meta.role().map_err(|_| RegistryError::WrongInstruction)?;

                Ok(Meta { address: address(meta.account)?, role })
            });

            Ok(SpanInstruction {
                program: address(instruction.program)?,
                accounts: metas.collect::<Result<_>>()?,
                data: Cow::Borrowed(instruction.data),
            })
        })
        .collect()
}

/// Each account of the span with its role in the span.
pub fn roles(span: &[SpanInstruction<'_>]) -> Vec<Meta> {
    span.iter().flat_map(|instruction| instruction.accounts.iter().copied()).collect()
}

/// A CPI passes on each signature that the caller has. So an account that a built instruction names
/// as a signer must be in `allowed`. Otherwise a key that no postcondition guards could sign.
pub fn check_signers(named: &[Meta], allowed: &[SpecAddress]) -> Result<()> {
    require!(signers_allowed(named, allowed), RegistryError::UnexpectedSigner);

    Ok(())
}

/// Whether every signer of `named` is in `allowed`. `proofs.rs` proves it.
pub fn signers_allowed(named: &[Meta], allowed: &[SpecAddress]) -> bool {
    named.iter().filter(|meta| meta.role.signer()).all(|meta| allowed.contains(&meta.address))
}

/// The payers that may sit only in a funder slot, and the slots that the approved
/// implementation declares besides System's and the associated token account program's. A payer
/// that is a signer input is never guarded: the interface requires that signer, and the
/// postconditions guard it.
pub struct SpanPayers<'d> {
    guarded: Vec<SpecAddress>,
    slots: Vec<FunderSlot<'d>>,
}

impl<'d> SpanPayers<'d> {
    pub fn of(recipe: &Recipe<'d>, signer_inputs: &[SpecAddress]) -> Result<Self> {
        let payers = recipe.payers();
        let guarded = [*payers.fee, *payers.rent].into_iter().filter(|payer| !signer_inputs.contains(payer)).collect();
        let slots = recipe.funder_slots().collect::<core::result::Result<_, _>>().map_err(refused)?;

        Ok(Self { guarded, slots })
    }

    /// Fails unless each guarded payer sits only in a funder slot, and a System funder slot spends
    /// at most the rent of what it funds (F33). So no instruction of the span can take a payer's
    /// lamports for anything but rent.
    pub fn check_slots(&self, span: &[SpanInstruction<'_>]) -> Result<()> {
        for (position, instruction) in span.iter().enumerate() {
            for (index, meta) in instruction.accounts.iter().enumerate() {
                if !self.guarded.contains(&meta.address) {
                    continue;
                }

                let slot = is_funder_slot(&self.slots, &instruction.program, &instruction.data, index);
                require!(slot && funds_rent_only(span, position)?, RegistryError::PayerOutsideFunderSlot);
            }
        }

        Ok(())
    }
}

/// Whether the instruction at `position` spends at most the rent of what it funds. Another program
/// than System sets the lamports of what it creates itself. The call after it counts only inside
/// the span.
fn funds_rent_only(span: &[SpanInstruction<'_>], position: usize) -> Result<bool> {
    let system_call = |position: usize| span.get(position).filter(|instruction| instruction.program == SYSTEM_PROGRAM);
    let addresses = |instruction: &SpanInstruction<'_>| -> Vec<SpecAddress> {
        instruction.accounts.iter().map(|meta| meta.address).collect()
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
    use intents_engine::ASSOCIATED_TOKEN_PROGRAM;
    use intents_spec::AccountRole;

    use super::*;

    const PAYER: SpecAddress = SpecAddress([1; 32]);
    const VAULT: SpecAddress = SpecAddress([2; 32]);

    fn instruction(program: SpecAddress, accounts: &[Meta], data: &'static [u8]) -> SpanInstruction<'static> {
        SpanInstruction { program, accounts: accounts.to_vec(), data: Cow::Borrowed(data) }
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
}
