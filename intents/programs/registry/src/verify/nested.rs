//! Witnesses of intent outputs. An intent output binds the instructions that the recipe's accounts
//! hold, such as a multisig's stored transaction, and what checks them when they run
//! (`sdp_intents_engine::intent_output`). Its witness is the intent that should build them. The
//! registry builds the witness as `check_intent` builds any intent, and compares the output with
//! the witness's instructions and either nothing or the witness itself as what checks them. A flow
//! witness's steps are as the stored checks hold them. It renders the witness's nested text, so a
//! signer reads the implementation, what the accounts hold, and what checks it when it runs. A
//! witness's own instructions do not run here, so its postconditions are not checked.
//!
//! A stated intent input is checked in `stated.rs`.
//!
//! The data is a count, then each witness in the order of the intent outputs, then the count of
//! stated intents, a stated flow's steps included, or nothing at all. Each witness's accounts end the instruction's accounts, in the
//! same order: the two indexes, the two versions, the implementation's table and a builder's last
//! round (`chain_len`), then any other account that its instructions or its message name.
//! `rent_payer` and the instructions index the accounts after the versions. A stated intent's build
//! follows its count, as a `Vec<u8>`, and two indexes for each stated intent follow the witnesses'
//! accounts. Its versions are among the recipe's accounts. A witness or a stated intent cannot hold
//! an intent of its own.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_engine::{intent_output, message_form, CheckedBy, MessageInstruction, Payers, Recipe};
use sdp_intents_render::{intent_outputs, Column, Name, NestedChecks, Values};
use sdp_intents_spec::builder::{IndexedInstruction, IndexedInstructions};
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{AccountRole, Address as SpecAddress, RecipeKind};

use crate::error::RegistryError;
use crate::state::{spec_address, version};
use crate::verify::chain::PassedAccounts;
use crate::verify::check::{compare_static, not_rendered, publisher, section};
use crate::verify::stated::{Stated, StatedText};
use crate::verify::{program_recipe, refused, registry, resolve, static_recipe};

struct Witness<'a> {
    chain_len: u8,
    rent_payer: u8,
    intent: &'a [u8],
    outputs: &'a [u8],
    bumps: &'a [u8],
    builder_bumps: &'a [u8],
    instructions: &'a [u8],
    /// The steps of a witnessed flow, or empty (`witness_flow.rs`).
    steps: &'a [u8],
    accounts: &'a [AccountView],
}

/// The accounts before the nested intents' accounts, each witness, and the stated intents' indexes.
pub struct Witnesses<'a> {
    pub own: &'a [AccountView],
    witnesses: Vec<Witness<'a>>,
    stated_indexes: &'a [AccountView],
    /// The stated intent's build as a borsh `Vec<u8>`, which the recipe's builder checks, or empty.
    pub stated_build: &'a [u8],
}

impl<'a> Witnesses<'a> {
    pub fn split(passed: &'a [AccountView], nested: &'a [u8]) -> Result<Self> {
        let mut reader = Reader(nested);
        let count = match nested.is_empty() {
            true => 0,
            false => reader.byte()?,
        };
        let headers = (0..count).map(|_| reader.witness()).collect::<Result<Vec<_>>>()?;
        let stated_intents = match nested.is_empty() {
            true => 0,
            false => reader.byte()?,
        };
        let stated_build = match stated_intents {
            0 => &[],
            _ => reader.prefixed_vec()?,
        };
        require!(reader.0.is_empty(), RegistryError::WrongWitness);

        let stated_len = usize::from(stated_intents).saturating_mul(2);
        let nested_accounts =
            headers.iter().try_fold(stated_len, |total, header| total.checked_add(header.accounts_len));
        let own_len =
            nested_accounts.and_then(|total| passed.len().checked_sub(total)).ok_or(RegistryError::WrongWitness)?;
        let (own, mut rest) = passed.split_at(own_len);
        let witnesses = headers
            .into_iter()
            .map(|header| {
                let (accounts, tail) = rest.split_at(header.accounts_len);
                rest = tail;

                Witness { accounts, ..header.witness }
            })
            .collect();

        Ok(Self { own, witnesses, stated_indexes: rest, stated_build })
    }

    /// The stated intent's text, once each implementation is approved (`stated.rs`).
    pub fn check_stated(&self, recipe: &Recipe<'_>, text: StatedText<'_>) -> Result<Option<String>> {
        Stated { own: self.own, indexes: self.stated_indexes, build: self.stated_build }.check(recipe, text)
    }

    /// Checks each witness against its intent output, and returns each witness's message in order,
    /// with the outer message's `names`.
    pub fn check(
        &self,
        recipe: &Recipe<'_>,
        outputs: &[u8],
        names: &[Name],
        unchecked: UncheckedOutputs,
    ) -> Result<Vec<String>> {
        let expected = intent_outputs(recipe, outputs).map_err(|_| RegistryError::WrongOutputs)?;
        require!(expected.len() == self.witnesses.len(), RegistryError::WrongWitness);

        expected.iter().zip(&self.witnesses).map(|(output, witness)| witness.check(output, names, unchecked)).collect()
    }
}

/// Whether a witness may match an intent output that nothing checks when it runs, such as a
/// transaction from the Squads app. `authorize_checked_intent` refuses one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UncheckedOutputs {
    Allowed,
    Refused,
}

impl Witness<'_> {
    fn check(&self, output: &[u8; 32], names: &[Name], unchecked: UncheckedOutputs) -> Result<String> {
        let [interface_index, implementation_index, interface_version, implementation_version, rest @ ..] =
            self.accounts
        else {
            return Err(RegistryError::WrongWitness.into());
        };
        let rent_payer = rest.get(usize::from(self.rent_payer)).ok_or(RegistryError::WrongWitness)?;
        let built = IndexedInstructions::parse(self.instructions)
            .map_err(|_| RegistryError::WrongWitness)?
            .collect::<core::result::Result<Vec<_>, _>>()
            .map_err(|_| RegistryError::WrongWitness)?;
        let part = Part {
            intent: self.intent,
            outputs: self.outputs,
            bumps: self.bumps,
            builder_bumps: self.builder_bumps,
            fixed: [interface_index, implementation_index, interface_version, implementation_version],
            chain: rest.get(..usize::from(self.chain_len)).ok_or(RegistryError::WrongWitness)?,
        };

        let form_hash = message_form_hash(&built, rest)?;
        let flow_steps = match self.steps.is_empty() {
            true => None,
            false => Some(crate::verify::witness_flow::tagged_steps(self.steps)?),
        };
        let checked_by = match &flow_steps {
            None => CheckedBy::Intent(self.intent),
            Some(steps) => CheckedBy::Flow { intent: self.intent, steps },
        };
        let output_of = |checked_by: &CheckedBy<'_>| intent_output(&form_hash, checked_by).map_err(refused);
        let checks = match output_of(&checked_by)? == *output {
            true => NestedChecks::Own,
            false => {
                require!(output_of(&CheckedBy::Nothing)? == *output, RegistryError::WitnessDiffers);
                require!(unchecked == UncheckedOutputs::Allowed, RegistryError::UncheckedOutput);

                NestedChecks::Nothing
            }
        };

        let message = match flow_steps {
            None => part.check(&built, rest, rent_payer, None, Shown { names, checks })?,
            Some(_) => crate::verify::witness_flow::check(
                &part,
                self.steps,
                &built,
                rest,
                rent_payer,
                Shown { names, checks },
            )?,
        };

        Ok(message)
    }
}

/// One intent whose instructions a witness holds: the witness, or a step of a witnessed flow. Its
/// two indexes and two versions, its implementation's table and a builder's last round.
pub(crate) struct Part<'a> {
    pub(crate) intent: &'a [u8],
    pub(crate) outputs: &'a [u8],
    pub(crate) bumps: &'a [u8],
    pub(crate) builder_bumps: &'a [u8],
    pub(crate) fixed: [&'a AccountView; 4],
    pub(crate) chain: &'a [AccountView],
}

/// How a witness's text shows: with the outer message's names, and what checks its instructions
/// when they run, as its intent output binds it.
#[derive(Clone, Copy)]
pub(crate) struct Shown<'n> {
    pub(crate) names: &'n [Name],
    pub(crate) checks: NestedChecks,
}

/// The flow that a part is a step of, which binds the part's inputs.
pub(crate) struct StepOf<'f> {
    pub(crate) flow: sdp_intents_spec::Implementation<'f>,
    pub(crate) flow_intent: sdp_intents_spec::Intent<'f>,
    pub(crate) step: u8,
}

impl Part<'_> {
    /// Checks `built` against what the part builds, and renders the part's nested text as `shown`
    /// says. `accounts` are the accounts that the instructions index.
    pub(crate) fn check(
        &self,
        built: &[IndexedInstruction<'_>],
        accounts: &[AccountView],
        rent_payer: &AccountView,
        step_of: Option<&StepOf<'_>>,
        shown: Shown<'_>,
    ) -> Result<String> {
        let [interface_index, implementation_index, interface_version, implementation_version] = self.fixed;
        let payer = spec_address(rent_payer.address());

        let interface_data = version::load(interface_version, DocumentKind::Interface)?;
        let implementation_data = version::load(implementation_version, DocumentKind::Implementation)?;
        let payers = Payers { fee: &payer, rent: &payer };
        let mut recipe = Recipe::parse_published(
            version::document(&interface_data)?,
            version::document(&implementation_data)?,
            self.intent,
            payers,
        )
        .map_err(refused)?;
        recipe.state_bumps(self.bumps).map_err(refused)?;
        recipe.state_builder_bumps(self.builder_bumps).map_err(refused)?;
        registry::check_passed_indexes(interface_index, implementation_index, registry::DocumentIds::of(&recipe))?;
        let nested = intent_outputs(&recipe, self.outputs).map_err(|_| RegistryError::WrongOutputs)?;
        require!(nested.is_empty(), RegistryError::NestedIntent);

        if let Some(step_of) = step_of {
            let binding = sdp_intents_spec::StepBinding {
                flow: step_of.flow,
                flow_intent: step_of.flow_intent,
                step: step_of.step,
                recovery: false,
                fee_payer: &payer,
                rent_payer: &payer,
                blanked: 0,
            };
            let options =
                |intent: &sdp_intents_spec::Intent<'_>| intent.options().map_err(|error| refused(error.into()));
            let bound = sdp_intents_spec::check_step_binding(&binding, recipe.intent()).is_ok()
                && options(recipe.intent())? == options(&step_of.flow_intent)?;
            require!(bound, RegistryError::NotTheFlowStep);
        }

        let chain = PassedAccounts::borrow(self.chain)?;
        resolve(&mut recipe, &chain)?;

        self.check_built(&recipe, &chain, built, accounts, rent_payer)?;

        let values = Values {
            recipe: &recipe,
            chain: &PassedAccounts::borrow(accounts)?,
            outputs: self.outputs,
            intents: &[],
            stated_intent: None,
            names: shown.names,
            unbound: 0,
        };
        let publishers = [publisher(accounts, *recipe.implementation())?];
        let part = values.nested_part(&publishers, Column::Message, shown.checks).map_err(not_rendered)?;

        Ok(part.nested_text())
    }

    /// The instructions are what the implementation builds, as `check_intent` compares them. A
    /// builder's signer would need a key that a multisig does not hold, so a witness has none.
    fn check_built(
        &self,
        recipe: &Recipe<'_>,
        chain: &PassedAccounts<'_>,
        built: &[IndexedInstruction<'_>],
        accounts: &[AccountView],
        rent_payer: &AccountView,
    ) -> Result<()> {
        match recipe.implementation().recipe().map_err(|error| refused(error.into()))? {
            RecipeKind::Static => {
                compare_static(recipe, chain, built, accounts)?;
                require!(static_recipe::outputs(recipe)? == self.outputs, RegistryError::WrongOutputs);
            }
            RecipeKind::Program => {
                let hashed = program_recipe::call(recipe, chain, rent_payer, &[])?;
                require!(hashed.outputs == self.outputs, RegistryError::WrongOutputs);
                require!(built.len() == hashed.num_instructions, RegistryError::WrongWitness);
                require!(hashed.signers.is_empty(), RegistryError::UnexpectedSigner);

                let section = section(built, accounts)?;
                require!(
                    anchor_lang::sha256(&section) == hashed.instructions_hash,
                    RegistryError::WrongInstructionsHash
                );
            }
            RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::Shielded
            | RecipeKind::Flow
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => return Err(RegistryError::WrongRecipeKind.into()),
        }

        Ok(())
    }
}

fn message_form_hash(built: &[IndexedInstruction<'_>], accounts: &[AccountView]) -> Result<[u8; 32]> {
    let resolved = built.iter().map(|instruction| Resolved::new(instruction, accounts)).collect::<Result<Vec<_>>>()?;
    let mut bytes = Vec::new();
    message_form(&resolved, |piece| bytes.extend_from_slice(piece)).map_err(refused)?;

    Ok(anchor_lang::sha256(&bytes))
}

/// An indexed instruction with its addresses looked up.
struct Resolved<'i> {
    program: SpecAddress,
    accounts: Vec<(SpecAddress, AccountRole)>,
    data: &'i [u8],
}

impl<'i> Resolved<'i> {
    fn new(instruction: &IndexedInstruction<'i>, accounts: &[AccountView]) -> Result<Self> {
        let address = |index: u8| {
            accounts.get(usize::from(index)).map(|view| spec_address(view.address())).ok_or(RegistryError::WrongWitness)
        };
        let metas = instruction
            .accounts
            .iter()
            .map(|meta| Ok((address(meta.account)?, meta.role().map_err(|_| RegistryError::WrongWitness)?)))
            .collect::<Result<Vec<_>>>()?;

        Ok(Self { program: address(instruction.program)?, accounts: metas, data: instruction.data })
    }
}

impl MessageInstruction for Resolved<'_> {
    fn program(&self) -> SpecAddress {
        self.program
    }

    fn account_count(&self) -> usize {
        self.accounts.len()
    }

    fn account(&self, index: usize) -> Option<(SpecAddress, AccountRole)> {
        self.accounts.get(index).copied()
    }

    fn data(&self) -> &[u8] {
        self.data
    }
}

/// A witness's header, before its accounts are known.
struct Header<'a> {
    accounts_len: usize,
    witness: Witness<'a>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8> {
        let (byte, rest) = self.0.split_first().ok_or(RegistryError::WrongWitness)?;
        self.0 = rest;

        Ok(*byte)
    }

    /// A borsh `Vec<u8>` with its length, as a builder reads it.
    fn prefixed_vec(&mut self) -> Result<&'a [u8]> {
        let whole = self.0;
        let len = self.vec()?.len();
        let end = len.checked_add(4).ok_or(RegistryError::WrongWitness)?;

        whole.get(..end).ok_or(RegistryError::WrongWitness.into())
    }

    /// A borsh `Vec<u8>`.
    fn vec(&mut self) -> Result<&'a [u8]> {
        let (len, rest) = self.0.split_first_chunk::<4>().ok_or(RegistryError::WrongWitness)?;
        let len = usize::try_from(u32::from_le_bytes(*len)).map_err(|_| RegistryError::WrongWitness)?;
        let (bytes, rest) = rest.split_at_checked(len).ok_or(RegistryError::WrongWitness)?;
        self.0 = rest;

        Ok(bytes)
    }

    /// The account count, `chain_len`, and `rent_payer`, then the intent, the outputs, the bumps,
    /// the builder's bumps, the instructions, and a flow's steps, each a `Vec<u8>`.
    fn witness(&mut self) -> Result<Header<'a>> {
        let accounts_len = usize::from(self.byte()?);
        let chain_len = self.byte()?;
        let rent_payer = self.byte()?;
        let witness = Witness {
            chain_len,
            rent_payer,
            intent: self.vec()?,
            outputs: self.vec()?,
            bumps: self.vec()?,
            builder_bumps: self.vec()?,
            instructions: self.vec()?,
            steps: self.vec()?,
            accounts: &[],
        };

        Ok(Header { accounts_len, witness })
    }
}
