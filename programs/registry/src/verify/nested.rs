//! Witnesses of intent outputs. An intent output binds the instructions that the recipe's accounts
//! hold, such as a multisig's stored transaction, and what checks them when they run
//! (`sdp_intents_engine::intent_output`). Its witness is the intent that should build them. The
//! registry builds the witness as `begin_inner_intent` builds any intent, and compares the output with
//! the witness's instructions and either nothing or the witness itself as what checks them. A flow
//! witness's steps are as the stored checks hold them. It renders the witness's nested text, so a
//! signer reads the implementation, what the accounts hold, and what checks it when it runs. A
//! witness's own instructions do not run here, so its postconditions are not checked.
//!
//! A stated intent input is checked in `stated.rs`.
//!
//! The data is [`NestedArgsV1`] in borsh, or empty for none. Each witness's accounts end the
//! instruction's accounts, in the same order. Two indexes for each stated intent follow them. A
//! stated intent's versions are among the recipe's accounts. A witness or a stated intent cannot
//! hold an intent of its own.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::{wincode, BORSH_CONFIG};
use sdp_intents_engine::{intent_output, message_form, CheckedBy, Payers, Recipe};
use sdp_intents_render::{intent_outputs, Column, MessagePart, Name, NestedChecks, Values};
use sdp_intents_spec::builder::IndexedInstructions;
use sdp_intents_spec::verify_args::BuilderPinAccounts;

use crate::error::RegistryError;
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::check::{not_rendered, publisher};
use crate::verify::program_recipe::BuilderApproval;
use crate::verify::registry::{ApprovedRecipe, ApprovedVersions, StatedBumps};
use crate::verify::span::{self, SpanCheck, SpanInstruction, SpanKind};
use crate::verify::stated::{Stated, StatedText};
use crate::verify::witness_flow::StepArgsV1;
use crate::verify::{refused, resolve};
use sdp_intents_spec::scope::Scope;

/// `nested` of the begin calls.
#[derive(AnchorDeserialize)]
#[cfg_attr(test, derive(AnchorSerialize))]
struct NestedArgsV1<'a> {
    /// Each witness, in the order of the intent outputs.
    witnesses: Vec<WitnessArgsV1<'a>>,
    stated: Option<StatedArgsV1<'a>>,
}

/// A witness. Its accounts are the two indexes, the two versions, the implementation's table and a
/// builder's last round (`chain_len`), then any other account that its instructions or its message
/// name. `rent_payer` and the instructions index the accounts after the versions.
#[derive(AnchorDeserialize)]
#[cfg_attr(test, derive(AnchorSerialize))]
struct WitnessArgsV1<'a> {
    accounts_len: u8,
    chain_len: u8,
    rent_payer: u8,
    intent: &'a [u8],
    outputs: &'a [u8],
    bumps: &'a [u8],
    builder_bumps: &'a [u8],
    instructions: &'a [u8],
    /// The steps of a witnessed flow, or none (`witness_flow.rs`).
    steps: Vec<StepArgsV1<'a>>,
}

#[derive(AnchorDeserialize)]
#[cfg_attr(test, derive(AnchorSerialize))]
struct StatedArgsV1<'a> {
    /// The stated intents, a stated flow's steps included.
    intents: u8,
    /// The build that the recipe's builder checks.
    build: &'a [u8],
}

impl<'a> NestedArgsV1<'a> {
    /// The whole of `nested` must be the arguments.
    fn parse(nested: &'a [u8]) -> Result<Self> {
        if nested.is_empty() {
            return Ok(Self { witnesses: Vec::new(), stated: None });
        }

        wincode::config::deserialize_exact(nested, BORSH_CONFIG).map_err(|_| RegistryError::WrongWitness.into())
    }

    fn stated_intents(&self) -> Result<usize> {
        match &self.stated {
            None => Ok(0),
            Some(stated) if stated.intents == 0 => Err(RegistryError::WrongWitness.into()),
            Some(stated) => Ok(usize::from(stated.intents)),
        }
    }

    /// The stated build behind its 4-byte length, because the builder reads `{builder.intent}` as a
    /// borsh `Vec<u8>`. Empty with no stated intent.
    fn stated_build(&self) -> Result<Vec<u8>> {
        let Some(stated) = &self.stated else { return Ok(Vec::new()) };
        let len = u32::try_from(stated.build.len()).map_err(|_| RegistryError::WrongWitness)?;

        Ok([&len.to_le_bytes()[..], stated.build].concat())
    }
}

struct Witness<'a> {
    args: WitnessArgsV1<'a>,
    accounts: &'a [AccountView],
}

/// The accounts before the nested intents' accounts, each witness, and the stated intents' indexes.
pub struct Witnesses<'a> {
    pub own: &'a [AccountView],
    witnesses: Vec<Witness<'a>>,
    stated_indexes: &'a [AccountView],
    pub program_data: &'a [AccountView],
    /// The stated intent's build as a borsh `Vec<u8>`, which the recipe's builder checks, or empty.
    pub stated_build: Vec<u8>,
    scope: Option<&'a Scope<'a>>,
}

impl<'a> Witnesses<'a> {
    pub fn split(passed: &'a [AccountView], nested: &'a [u8], scope: Option<&'a Scope<'a>>) -> Result<Self> {
        let BuilderPinAccounts { count, nested } =
            BuilderPinAccounts::parse(nested).ok_or(RegistryError::WrongWitness)?;
        let ordinary = passed.len().checked_sub(count).ok_or(RegistryError::WrongWitness)?;
        let (passed, program_data) = passed.split_at(ordinary);
        let args = NestedArgsV1::parse(nested)?;
        let stated_build = args.stated_build()?;
        let stated_len = args.stated_intents()?.saturating_mul(2);
        let nested_accounts = args
            .witnesses
            .iter()
            .try_fold(stated_len, |total, witness| total.checked_add(usize::from(witness.accounts_len)));
        let own_len =
            nested_accounts.and_then(|total| passed.len().checked_sub(total)).ok_or(RegistryError::WrongWitness)?;
        let (own, mut rest) = passed.split_at(own_len);
        let witnesses = args
            .witnesses
            .into_iter()
            .map(|args| {
                let (accounts, tail) = rest.split_at(usize::from(args.accounts_len));
                rest = tail;

                Witness { args, accounts }
            })
            .collect();

        Ok(Self { own, witnesses, stated_indexes: rest, stated_build, program_data, scope })
    }

    /// The stated intent's text, once each implementation is approved (`stated.rs`).
    pub fn check_stated(&self, recipe: &Recipe<'_>, text: StatedText<'_>) -> Result<Option<String>> {
        Stated {
            own: self.own,
            indexes: self.stated_indexes,
            build: &self.stated_build,
            program_data: self.program_data,
            scope: self.scope,
        }
        .check(recipe, text)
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

        let context = WitnessContext { names, unchecked, program_data: self.program_data, scope: self.scope };

        expected.iter().zip(&self.witnesses).map(|(output, witness)| witness.check(output, &context)).collect()
    }
}

/// Whether a witness may match an intent output that nothing checks when it runs, such as a
/// transaction from the Squads app. A calling program whose scope limits the intents that it runs
/// passes `Refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum UncheckedOutputs {
    Allowed,
    Refused,
    /// The caller chooses the label owner. The registry refuses unchecked outputs.
    SignedText {
        label_owner: Address,
        issued_at: u64,
        scope: Option<Address>,
        declared_outflow: Option<u64>,
    },
    PreviewSignedText {
        label_owner: Address,
        issued_at: u64,
        scope: Option<Address>,
        declared_outflow: Option<u64>,
    },
}

impl UncheckedOutputs {
    pub(super) fn signed_text(self) -> Option<SignedText> {
        match self {
            Self::SignedText { label_owner, issued_at, scope, declared_outflow }
            | Self::PreviewSignedText { label_owner, issued_at, scope, declared_outflow } => {
                Some(SignedText { label_owner, issued_at, scope, declared_outflow })
            }
            Self::Allowed | Self::Refused => None,
        }
    }
}

pub(super) struct SignedText {
    pub label_owner: Address,
    pub issued_at: u64,
    pub scope: Option<Address>,
    pub declared_outflow: Option<u64>,
}

struct WitnessContext<'a> {
    names: &'a [Name],
    unchecked: UncheckedOutputs,
    program_data: &'a [AccountView],
    scope: Option<&'a Scope<'a>>,
}

impl Witness<'_> {
    /// Its own frame: inlined into the iteration of [`Witnesses::check`], it overflows the 4 KB frame.
    #[inline(never)]
    fn check(&self, output: &[u8; 32], context: &WitnessContext<'_>) -> Result<String> {
        let args = &self.args;
        let [interface_index, implementation_index, interface_version, implementation_version, rest @ ..] =
            self.accounts
        else {
            return Err(RegistryError::WrongWitness.into());
        };
        let rent_payer = rest.get(usize::from(args.rent_payer)).ok_or(RegistryError::WrongWitness)?;
        let built = IndexedInstructions::parse(args.instructions)
            .map_err(|_| RegistryError::WrongWitness)?
            .collect::<core::result::Result<Vec<_>, _>>()
            .map_err(|_| RegistryError::WrongWitness)?;
        let part = Part {
            intent: args.intent,
            outputs: args.outputs,
            bumps: args.bumps,
            builder_bumps: args.builder_bumps,
            fixed: [interface_index, implementation_index, interface_version, implementation_version],
            chain: rest.get(..usize::from(args.chain_len)).ok_or(RegistryError::WrongWitness)?,
        };

        let span = span::from_indexed(&built, rest)?;
        let form_hash = message_form_hash(&span)?;
        // Every step binds the output, and `witness_flow::check` checks that the flow names each one.
        let tagged_steps: Vec<&[u8]> = args.steps.iter().map(|step| step.intent).collect();
        let checked_by = match tagged_steps.is_empty() {
            true => CheckedBy::Intent(args.intent),
            false => CheckedBy::Flow { intent: args.intent, steps: &tagged_steps },
        };
        let output_of = |checked_by: &CheckedBy<'_>| intent_output(&form_hash, checked_by).map_err(refused);
        let checks = match output_of(&checked_by)? == *output {
            true => NestedChecks::Own,
            false => {
                require!(output_of(&CheckedBy::Nothing)? == *output, RegistryError::WitnessDiffers);
                require!(context.unchecked == UncheckedOutputs::Allowed, RegistryError::UncheckedOutput);

                NestedChecks::Nothing
            }
        };
        let shown = Shown { names: context.names, checks, program_data: context.program_data, scope: context.scope };

        match args.steps.is_empty() {
            true => Ok(part.check(&span, rest, rent_payer, None, shown)?.nested_text()),
            false => crate::verify::witness_flow::check(&part, &args.steps, &span, rest, rent_payer, shown),
        }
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
    pub(crate) program_data: &'n [AccountView],
    pub(crate) scope: Option<&'n Scope<'n>>,
}

/// The flow that a part is a step of, which binds the part's inputs.
pub(crate) struct StepOf<'f> {
    pub(crate) flow: sdp_intents_spec::Implementation<'f>,
    pub(crate) flow_intent: sdp_intents_spec::Intent<'f>,
    pub(crate) step: u8,
}

impl Part<'_> {
    /// Checks `built` against what the part builds, and renders the part's nested part as `shown`
    /// says. `accounts` are the accounts that the instructions index.
    pub(crate) fn check(
        &self,
        built: &[SpanInstruction<'_>],
        accounts: &[AccountView],
        rent_payer: &AccountView,
        step_of: Option<&StepOf<'_>>,
        shown: Shown<'_>,
    ) -> Result<MessagePart> {
        let payer = spec_address(rent_payer.address());
        let versions = ApprovedVersions::load(self.fixed)?;
        let payers = Payers { fee: &payer, rent: &payer };
        let bumps = StatedBumps { implementation: self.bumps, builder: self.builder_bumps };
        let ApprovedRecipe { mut recipe, pin } = versions.recipe(self.intent, payers, bumps)?;
        super::scope::check(shown.scope, &recipe)?;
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

        let check = SpanCheck {
            recipe: &recipe,
            chain: &chain,
            rent_payer,
            stated_build: &[],
            outputs: self.outputs,
            builder_approval: BuilderApproval { pin, program_data: shown.program_data },
        };
        check.check(built, SpanKind::Witness)?;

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
        values.nested_part(&publishers, Column::Message, shown.checks).map_err(not_rendered)
    }
}

fn message_form_hash(span: &[SpanInstruction<'_>]) -> Result<[u8; 32]> {
    let mut bytes = Vec::new();
    message_form(span, |piece| bytes.extend_from_slice(piece)).map_err(refused)?;

    Ok(anchor_lang::sha256(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_text_policy_has_the_inner_intent_discriminator() {
        use sdp_intents_spec::verify_args::{INNER_PREVIEW_SIGNED_TEXT_POLICY, INNER_SIGNED_TEXT_POLICY};

        let label_owner = Address::new_from_array([9; 32]);
        let issued_at = 7u64;
        for (policy, discriminator) in [
            (
                UncheckedOutputs::SignedText { label_owner, issued_at, scope: None, declared_outflow: None },
                INNER_SIGNED_TEXT_POLICY,
            ),
            (
                UncheckedOutputs::PreviewSignedText { label_owner, issued_at, scope: None, declared_outflow: None },
                INNER_PREVIEW_SIGNED_TEXT_POLICY,
            ),
        ] {
            let encoded = wincode::config::serialize(&policy, BORSH_CONFIG).unwrap();
            assert_eq!(
                encoded.as_slice(),
                [&[discriminator][..], &[9; 32], &issued_at.to_le_bytes(), &[0, 0]].concat()
            );
        }
    }

    fn written(stated: Option<StatedArgsV1<'_>>) -> Vec<u8> {
        wincode::config::serialize(&NestedArgsV1 { witnesses: Vec::new(), stated }, BORSH_CONFIG).unwrap()
    }

    #[test]
    fn nested_arguments_with_a_trailing_byte_fail() {
        let mut bytes = written(Some(StatedArgsV1 { intents: 1, build: &[7, 8] }));
        assert!(NestedArgsV1::parse(&bytes).is_ok());

        bytes.push(0);
        assert!(NestedArgsV1::parse(&bytes).is_err());
    }

    /// The recipe's builder reads `{builder.intent}` as a borsh `Vec<u8>`.
    #[test]
    fn the_stated_build_keeps_its_borsh_length() {
        let bytes = written(Some(StatedArgsV1 { intents: 1, build: &[7, 8] }));
        let args = NestedArgsV1::parse(&bytes).unwrap();

        assert_eq!(args.stated_build().unwrap(), [2, 0, 0, 0, 7, 8]);
        assert_eq!(args.stated_intents().unwrap(), 1);
    }

    #[test]
    fn a_stated_build_without_a_stated_intent_fails() {
        let bytes = written(Some(StatedArgsV1 { intents: 0, build: &[7, 8] }));

        assert!(NestedArgsV1::parse(&bytes).unwrap().stated_intents().is_err());
    }

    #[test]
    fn empty_nested_arguments_hold_nothing() {
        let args = NestedArgsV1::parse(&[]).unwrap();

        assert!(args.witnesses.is_empty());
        assert!(args.stated_build().unwrap().is_empty());
        assert_eq!(args.stated_intents().unwrap(), 0);
        assert_eq!(NestedArgsV1::parse(&written(None)).unwrap().stated_intents().unwrap(), 0);
    }
}
