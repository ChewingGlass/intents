//! One intent on its way to instructions: `bind` checks the documents, `resolve` runs until the chain
//! holds every account that the recipe reads, and `instructions` builds.

use intents_spec::builder::PAYER_RENT_PLACEHOLDER;
use intents_spec::wire::{Accounts, Outputs as OutputTable};
use intents_spec::{Address, Implementation, Index, InputSchema, Intent, Interface, RecipeKind};

use crate::documents::{BoundDocuments, Checked, Documents};
use crate::hints::{AccountChecks, HintAccounts};
use crate::instructions::build;
use crate::resolve::{AccountSet, Addresses};
use crate::value::{Context, Outputs};
use crate::{BuiltInstruction, Chain, EngineError, Instructions, NoAccounts, Payers};

/// An associated token account of an implementation: its owner, its mint, and its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamedAta {
    pub owner: Address,
    pub mint: Address,
    pub token_program: Address,
    pub address: Address,
}

/// The bump of each program address of an implementation, in implementation order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bumps {
    values: [u8; 32],
    len: usize,
}

impl Bumps {
    pub fn as_slice(&self) -> &[u8] {
        self.values.get(..self.len).unwrap_or_default()
    }

    fn push(&mut self, bump: u8) {
        if let Some(slot) = self.values.get_mut(self.len) {
            *slot = bump;
            self.len = self.len.saturating_add(1);
        }
    }
}

/// A builder call holds at most 64 accounts, the account limit of a v1 transaction.
const MAX_BUILDER_ACCOUNTS: usize = 64;

/// The recipe of one intent, with the accounts that `resolve` has derived. It holds about 1.3 KB, so
/// a program can keep it in one stack frame.
pub struct Recipe<'a> {
    documents: Documents<'a>,
    addresses: Addresses,
    missing_hints: HintAccounts,
    account_checks: AccountChecks,
    complete: bool,
}

/// An intent that the signer states as an input, such as a multisig proposal's transaction.
#[derive(Clone, Copy, Debug)]
pub struct StatedIntent<'a> {
    pub document: &'a [u8],
    pub versions: crate::stated::StatedVersions,
}

pub enum Resolution<'r> {
    /// Every address is derived, every owner hint holds, and the chain holds every account that
    /// the instructions read.
    Complete,
    /// The chain must hold these accounts before the next `resolve`.
    Missing(Missing<'r>),
}

/// The accounts that the next `resolve` needs, each address once.
pub struct Missing<'r> {
    addresses: &'r Addresses,
    accounts: AccountSet,
    hints: &'r [Address],
}

impl<'r> Missing<'r> {
    pub fn addresses(&self) -> impl Iterator<Item = &'r Address> + use<'r> {
        let addresses = self.addresses;
        let accounts = self.accounts;
        let in_accounts = move |hint: &&Address| accounts.iter().any(|account| addresses.get(account) == Some(*hint));

        accounts
            .iter()
            .filter_map(move |account| addresses.get(account))
            .chain(self.hints.iter().filter(move |hint| !in_accounts(hint)))
    }
}

impl<'a> Recipe<'a> {
    /// Checks that the intent names both documents, that the implementation implements the
    /// interface at its version, that each input holds a value of its type, and that the input
    /// checks of `applies` hold. An optional input that the recipe does not read must be absent,
    /// because a recipe that does not read an input cannot fail on it. The owner hints of
    /// `applies` need account data, so `resolve` checks them. `checked` says which input checks run.
    pub fn bind(
        interface: Interface<'a>,
        implementation: Implementation<'a>,
        intent: Intent<'a>,
        payers: Payers<'a>,
        checked: Checked,
    ) -> Result<Self, EngineError> {
        let BoundDocuments { documents, account_checks } =
            Documents::bind(interface, implementation, intent, payers, checked)?;
        let mut addresses = Addresses::default();
        addresses.stated_intent = crate::stated::stated_versions(&documents)?;

        Ok(Self { documents, addresses, missing_hints: HintAccounts::default(), account_checks, complete: false })
    }

    /// The intent that the signer states as an input, and the version accounts that it names.
    pub fn stated_intent(&self) -> Result<Option<StatedIntent<'a>>, EngineError> {
        self.addresses
            .stated_intent
            .map(|versions| {
                let document = crate::stated::stated_document(&self.documents, versions.input)?;

                Ok(StatedIntent { document, versions })
            })
            .transpose()
    }

    /// [`Recipe::parse_published`] for a stated intent's build. The stated payer pays both fees, so
    /// the registry and the planner raise the same entries ([`Recipe::signing_addresses`]). The
    /// default address names no payer.
    pub fn parse_stated(
        interface: &'a [u8],
        implementation: &'a [u8],
        intent: &'a [u8],
        stated_payer: &'a Address,
    ) -> Result<Self, EngineError> {
        Self::parse_published(interface, implementation, intent, Payers { fee: stated_payer, rent: stated_payer })
    }

    /// Parses the intent, and reads the two documents that the registry published without its
    /// checks, then binds them. A program reads the documents from the registry's version accounts.
    pub fn parse_published(
        interface: &'a [u8],
        implementation: &'a [u8],
        intent: &'a [u8],
        payers: Payers<'a>,
    ) -> Result<Self, EngineError> {
        Self::bind(
            Interface::parse_published(interface)?,
            Implementation::parse_published(implementation)?,
            Intent::parse(intent)?,
            payers,
            Checked::Public,
        )
    }

    /// Parses the three documents, then binds them.
    #[cfg(not(target_os = "solana"))]
    pub fn parse(
        interface: &'a [u8],
        implementation: &'a [u8],
        intent: &'a [u8],
        payers: Payers<'a>,
    ) -> Result<Self, EngineError> {
        Self::bind(
            Interface::parse(interface)?,
            Implementation::parse(implementation)?,
            Intent::parse(intent)?,
            payers,
            Checked::All,
        )
    }

    /// [`Recipe::parse`] for an intent whose amounts are placeholders, which no amount bound checks.
    /// Only a client that finds an output before it knows the amounts uses it.
    #[cfg(not(target_os = "solana"))]
    pub fn parse_unbounded(
        interface: &'a [u8],
        implementation: &'a [u8],
        intent: &'a [u8],
        payers: Payers<'a>,
    ) -> Result<Self, EngineError> {
        Self::bind(
            Interface::parse(interface)?,
            Implementation::parse(implementation)?,
            Intent::parse(intent)?,
            payers,
            Checked::Unbounded,
        )
    }

    /// Derives every address that the chain's data allows, and checks the owner hints. `Missing`
    /// holds every account whose data the next step needs: one `read` address level, the resolved `read`
    /// accounts, and the hint accounts.
    ///
    /// The service fetches them in one call, with every resolved account that its cache does not
    /// hold, so the last fetch also loads the simulation. A program holds every account already, so
    /// one call completes or fails.
    pub fn resolve<C: Chain>(&mut self, chain: &C) -> Result<Resolution<'_>, EngineError> {
        let accounts = self.documents.derive_addresses(&mut self.addresses, chain)?;
        self.missing_hints = self.documents.check_hints(self.account_checks, &self.addresses, chain)?;

        if !accounts.is_empty() || !self.missing_hints.as_slice().is_empty() {
            return Ok(Resolution::Missing(Missing {
                addresses: &self.addresses,
                accounts,
                hints: self.missing_hints.as_slice(),
            }));
        }

        if let Some(account) = self.documents.first_unresolved(&self.addresses)? {
            return Err(EngineError::Unresolved { account });
        }

        self.complete = true;

        Ok(Resolution::Complete)
    }

    /// States the bump of each program address of the implementation, in implementation order, so that each
    /// derives with one hash. A program states the bumps that the plan holds. Only the canonical
    /// bump is supported, and the signer's verifier checks offchain that each bump is canonical.
    pub fn state_bumps(&mut self, bumps: &[u8]) -> Result<(), EngineError> {
        let accounts = self.documents.program_addresses()?;

        if accounts.len() != bumps.len() {
            return Err(EngineError::WrongBumps);
        }

        accounts.iter().zip(bumps).for_each(|(account, bump)| self.addresses.state_bump(account, *bump));

        Ok(())
    }

    /// The builder bumps that [`Recipe::state_builder_bumps`] stated, without their borsh length.
    pub fn builder_bumps(&self) -> &[u8] {
        self.addresses.builder_bumps().get(4..).unwrap_or_default()
    }

    /// States the canonical bumps of the builder's program addresses, which the builder call names
    /// as `{builder.bumps}`. A program states the bumps that the builder returned in the
    /// simulation. The builder refuses any bump that is not canonical.
    pub fn state_builder_bumps(&mut self, bumps: &[u8]) -> Result<(), EngineError> {
        self.addresses.state_builder_bumps(bumps).ok_or(EngineError::WrongBumps)
    }

    /// Takes the address of each account of the implementation from `landed`, the accounts that a
    /// landed call holds from the start of the implementation's table, and states `bumps`. History
    /// renders a landed call so, because the state that a seed or an address reads can change after
    /// the call ran. The registry checked these accounts against the recipe when the call ran.
    #[cfg(not(target_os = "solana"))]
    pub fn state_landed_accounts(&mut self, landed: &[Address], bumps: &[u8]) -> Result<(), EngineError> {
        let table_len = self.documents.implementation.accounts()?.len();
        let table = landed.get(..table_len).ok_or(EngineError::ShortLandedAccounts)?;
        self.state_bumps(bumps)?;

        table
            .iter()
            .zip((0u8..).map(Index::new))
            .for_each(|(address, account)| self.addresses.set_address(account, *address));

        Ok(())
    }

    /// The bump of each program address of the implementation, in implementation order, once `resolve` completes.
    pub fn bumps(&self) -> Result<Bumps, EngineError> {
        let accounts = self.documents.program_addresses()?;
        let mut bumps = Bumps::default();

        for account in accounts.iter() {
            bumps.push(self.addresses.bump(account).ok_or(EngineError::Unresolved { account })?);
        }

        Ok(bumps)
    }

    /// Each associated token account that the implementation names and resolved, with its owner and mint.
    pub fn associated_token_accounts(&self) -> impl Iterator<Item = NamedAta> + '_ {
        let context = self.address_context();
        let accounts = self.documents.implementation.accounts().unwrap_or_default();

        accounts.iter().zip((0u8..).map(Index::new)).filter_map(move |(account, index)| {
            let intents_spec::AddressSource::Ata { owner, mint, token_program } = account.address().ok()? else {
                return None;
            };

            Some(NamedAta {
                owner: *context.address(owner).ok()?,
                mint: *context.address(mint).ok()?,
                token_program: *context.address(token_program).ok()?,
                address: *self.addresses.get(index)?,
            })
        })
    }

    /// The address of each account of the implementation that resolved, in implementation order.
    pub fn resolved_addresses(&self) -> impl Iterator<Item = &Address> + '_ {
        self.addresses.resolved()
    }

    /// The address of account `account` of the implementation. A program compares it with the account that
    /// its instruction holds at that place.
    pub fn address(&self, account: Index<Accounts>) -> Option<&Address> {
        self.addresses.get(account)
    }

    /// The address of a name of the implementation (`intents_spec::NameV1`), once `resolve`
    /// completes.
    pub fn name_address(&self, name: &intents_spec::NameV1) -> Result<Address, EngineError> {
        if !self.complete {
            return Err(EngineError::NotResolved);
        }

        self.address_context().name_address(name)
    }

    /// The account that pays for the stated intent, which the implementation names
    /// (`intents_spec::AccountV1::stated_payer`), or `None` when no account does.
    pub fn stated_payer(&self) -> Result<Option<&Address>, EngineError> {
        let Some(account) = self.documents.implementation.stated_payer()? else { return Ok(None) };

        self.addresses.get(account).map(Some).ok_or(EngineError::Unresolved { account })
    }

    /// The address of the stated intent's signer input at `position` among those that are not the
    /// stated payer. It needs only the accounts that its seeds name, so it serves before
    /// `resolve` completes.
    #[cfg(not(target_os = "solana"))]
    pub fn stated_signer(&self, position: u8) -> Result<Address, EngineError> {
        let signers = self.documents.implementation.stated_signers()?.ok_or(EngineError::BadStatedSigner)?;

        self.address_context().stated_signer(signers, position)
    }

    /// The address that the implementation binds to output `output`. A static recipe binds every
    /// output. A builder or an endpoint returns each output that is not bound.
    pub fn output_address(&self, output: Index<OutputTable>) -> Result<&Address, EngineError> {
        self.address_context().output_address(output)
    }

    /// Each output that the implementation binds holds the address of its account in `outputs`,
    /// which a builder returned in borsh.
    pub fn check_bound_outputs(&self, outputs: &[u8]) -> Result<(), EngineError> {
        let bound = self.address_context();
        let returned = Context { outputs: Outputs::Returned(outputs), ..bound };

        for (value, index) in returned.returned_outputs()?.zip((0u8..).map(Index::new)) {
            let value = value.map_err(|_| EngineError::WrongOutput { output: index })?;

            match bound.output_address(index) {
                Ok(address) if address.0.as_slice() != value.bytes => {
                    return Err(EngineError::WrongOutput { output: index })
                }
                Ok(_) | Err(EngineError::UnboundOutput { .. }) => {}
                Err(error) => return Err(error),
            }
        }

        Ok(())
    }

    pub fn interface(&self) -> &Interface<'a> {
        &self.documents.interface
    }

    pub fn implementation(&self) -> &Implementation<'a> {
        &self.documents.implementation
    }

    pub fn intent(&self) -> &Intent<'a> {
        &self.documents.intent
    }

    /// The inputs of the interface and of the implementation, in the order of the intent.
    pub fn schema(&self) -> InputSchema<'a> {
        self.documents.schema()
    }

    pub fn payers(&self) -> Payers<'a> {
        self.documents.payers
    }

    /// The instructions of a static recipe.
    pub fn instructions<'r, C: Chain>(&'r self, chain: &'r C) -> Result<Instructions<'r, C>, EngineError> {
        Instructions::new(self.context(RecipeKind::Static, chain)?)
    }

    /// The value of computed output `output` of a static read, once `resolve` completes.
    #[cfg(not(target_os = "solana"))]
    pub fn computed_output<C: Chain>(&self, chain: &C, output: u8) -> Result<crate::Computed, EngineError> {
        self.context(RecipeKind::Read, chain)?.computed_output(output)
    }

    /// The notes of a shielded recipe. Each note resolves as a static recipe's instruction does.
    #[cfg(not(target_os = "solana"))]
    pub fn notes<'r, C: Chain>(&'r self, chain: &'r C) -> Result<Instructions<'r, C>, EngineError> {
        Instructions::new(self.context(RecipeKind::Shielded, chain)?)
    }

    /// The builder call of a program recipe: the implementation's accounts, again readonly, then `extra_accounts`, which
    /// the builder asked for in earlier rounds. Every extra account is readonly, and none is a
    /// payer, so the builder can change nothing.
    pub fn builder_call<'r, C: Chain>(
        &'r self,
        chain: &'r C,
        extra_accounts: &'r [Address],
    ) -> Result<BuiltInstruction<'r, C>, EngineError> {
        self.stated_builder_call(chain, extra_accounts, &[])
    }

    /// `builder_call` with the stated intent's build, a borsh `Vec<u8>`, as `{builder.intent}`.
    pub fn stated_builder_call<'r, C: Chain>(
        &'r self,
        chain: &'r C,
        extra_accounts: &'r [Address],
        stated_build: &'r [u8],
    ) -> Result<BuiltInstruction<'r, C>, EngineError> {
        let context = Context { stated_build, ..self.context(RecipeKind::Program, chain)? };
        let call = self
            .documents
            .implementation
            .instructions()?
            .first()
            .ok_or(EngineError::WrongRecipe { expected: RecipeKind::Program })?;
        let built = build(context, call, extra_accounts, true)?;

        if built.accounts_len() > MAX_BUILDER_ACCOUNTS {
            return Err(EngineError::TooManyAccounts);
        }

        let payers = self.payers();
        let names_payer =
            |address: &Address| address == payers.fee || address == payers.rent || *address == PAYER_RENT_PLACEHOLDER;

        if extra_accounts.iter().any(names_payer) {
            return Err(EngineError::PayerAccount);
        }

        Ok(built)
    }

    fn context<'r, C: Chain>(&'r self, kind: RecipeKind, chain: &'r C) -> Result<Context<'r, C>, EngineError> {
        if !self.complete {
            return Err(EngineError::NotResolved);
        }

        if self.documents.implementation.recipe()? != kind {
            return Err(EngineError::WrongRecipe { expected: kind });
        }

        Ok(Context::new(self.documents, &self.addresses, chain))
    }

    /// A context with no account data, for reads that need only addresses.
    pub(crate) fn address_context(&self) -> Context<'_, NoAccounts> {
        Context::new(self.documents, &self.addresses, &NoAccounts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recipe_fits_a_stack_frame() {
        assert!(core::mem::size_of::<Recipe>() <= 1_408);
    }
}
