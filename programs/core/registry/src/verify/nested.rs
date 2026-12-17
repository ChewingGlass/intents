//! Output intents of intent outputs. An intent output binds the instructions that the recipe's accounts
//! hold, such as a multisig's stored transaction, and what checks them when they run
//! (`intents_engine::intent_output`). Its output intent is the intent that should build them. The
//! registry builds the output intent as `begin_inner_intent` builds any intent, and compares the output with
//! the output intent's instructions and either nothing or the output intent itself as what checks them. It
//! renders the output intent's nested text, so a signer reads the implementation, what the accounts hold, and what checks it when it runs. A
//! output intent's own instructions do not run here, so its postconditions are not checked.
//!
//! A stated intent input is checked in `stated.rs`.
//!
//! The data is [`EncodedNestedIntents`]. Each output intent's accounts end the instruction's accounts, in the same
//! order. The stated intent's two indexes follow them. A
//! stated intent's versions are among the recipe's accounts. An output intent or a stated intent cannot
//! hold an intent of its own.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{intent_output, message_form, CheckedBy, Payers, Recipe};
use intents_render::{intent_outputs, Column, MessagePart, Name, NestedChecks, Values};
use intents_spec::builder::IndexedInstructions;

use crate::error::RegistryError;
use crate::intent_args::{AccountCount, EncodedNestedIntents, OutputIntentArgsV1, StatedArgsV1};
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::inner_text::{not_rendered, publisher};
use crate::verify::program_recipe::BuilderApproval;
use crate::verify::registry::{ApprovedRecipe, ApprovedVersions, StatedBumps};
use crate::verify::span::{self, SpanCheck, SpanInstruction, SpanKind};
use crate::verify::stated::{Stated, StatedText};
use crate::verify::{refused, resolve};
use intents_spec::registry::scope::Scope;

/// The stated build behind its 4-byte length, because the builder reads `{builder.intent}` as a
/// borsh `Vec<u8>`. Empty with no stated intent.
fn stated_build(stated: Option<StatedArgsV1<'_>>) -> Result<Vec<u8>> {
    let Some(stated) = stated else { return Ok(Vec::new()) };
    let len = u32::try_from(stated.build.len()).map_err(|_| RegistryError::WrongNestedIntent)?;

    Ok([&len.to_le_bytes()[..], stated.build].concat())
}

/// The stated intent's interface index and implementation index, or none.
fn stated_indexes(stated: Option<StatedArgsV1<'_>>) -> usize {
    match stated {
        None => 0,
        Some(_) => 2,
    }
}

struct OutputIntent<'a> {
    args: OutputIntentArgsV1<'a>,
    accounts: &'a [AccountView],
}

/// The accounts before the nested intents' accounts, each output intent, and the stated intents' indexes.
pub struct NestedIntentAccounts<'a> {
    pub own: &'a [AccountView],
    output_intents: Vec<OutputIntent<'a>>,
    stated_indexes: &'a [AccountView],
    pub program_data: &'a [AccountView],
    /// The stated intent's build as a borsh `Vec<u8>`, which the recipe's builder checks, or empty.
    pub stated_build: Vec<u8>,
    scope: Option<&'a Scope<'a>>,
}

impl<'a> NestedIntentAccounts<'a> {
    pub fn split(
        passed: &'a [AccountView],
        nested: EncodedNestedIntents<'a>,
        builder_program_data: AccountCount,
        scope: Option<&'a Scope<'a>>,
    ) -> Result<Self> {
        let nested = nested.decode().map_err(|_| RegistryError::WrongNestedIntent)?;
        let ordinary =
            passed.len().checked_sub(builder_program_data.count()).ok_or(RegistryError::WrongNestedIntent)?;
        let (passed, program_data) = passed.split_at(ordinary);
        let stated_build = stated_build(nested.stated)?;
        let nested_accounts =
            nested.output_intents.iter().try_fold(stated_indexes(nested.stated), |total, output_intent| {
                total.checked_add(output_intent.accounts_len.count())
            });
        let own_len = nested_accounts
            .and_then(|total| passed.len().checked_sub(total))
            .ok_or(RegistryError::WrongNestedIntent)?;
        let (own, mut rest) = passed.split_at(own_len);
        let output_intents = nested
            .output_intents
            .into_iter()
            .map(|args| {
                let (accounts, tail) = rest.split_at(args.accounts_len.count());
                rest = tail;

                OutputIntent { args, accounts }
            })
            .collect();

        Ok(Self { own, output_intents, stated_indexes: rest, stated_build, program_data, scope })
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

    /// Checks each output intent against its intent output, and returns each output intent's message in order,
    /// with the outer message's `names`.
    pub fn check_output_intents(
        &self,
        recipe: &Recipe<'_>,
        outputs: &[u8],
        names: &[Name],
        unchecked: UncheckedOutputs,
    ) -> Result<Vec<String>> {
        let expected = intent_outputs(recipe, outputs).map_err(|_| RegistryError::WrongOutputs)?;
        require!(expected.len() == self.output_intents.len(), RegistryError::WrongNestedIntent);

        let context = OutputIntentContext { names, unchecked, program_data: self.program_data, scope: self.scope };

        expected
            .iter()
            .zip(&self.output_intents)
            .map(|(output, output_intent)| output_intent.check(output, &context))
            .collect()
    }
}

/// Whether an output intent may match an intent output that nothing checks when it runs, such as a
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
    /// Whether the caller asks for the text only, with no account written.
    pub(super) fn previews(self) -> bool {
        matches!(self, Self::PreviewSignedText { .. })
    }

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

struct OutputIntentContext<'a> {
    names: &'a [Name],
    unchecked: UncheckedOutputs,
    program_data: &'a [AccountView],
    scope: Option<&'a Scope<'a>>,
}

impl OutputIntent<'_> {
    /// Its own frame: inlined into the iteration of [`NestedIntentAccounts::check_output_intents`], it overflows the 4 KB frame.
    #[inline(never)]
    fn check(&self, output: &[u8; 32], context: &OutputIntentContext<'_>) -> Result<String> {
        let args = &self.args;
        let [interface_index, implementation_index, interface_version, implementation_version, rest @ ..] =
            self.accounts
        else {
            return Err(RegistryError::WrongNestedIntent.into());
        };
        let rent_payer = args.rent_payer.of(rest).ok_or(RegistryError::WrongNestedIntent)?;
        let built = IndexedInstructions::parse(args.instructions)
            .map_err(|_| RegistryError::WrongNestedIntent)?
            .collect::<core::result::Result<Vec<_>, _>>()
            .map_err(|_| RegistryError::WrongNestedIntent)?;
        let part = Part {
            intent: args.intent,
            outputs: args.outputs,
            bumps: args.bumps,
            builder_bumps: args.builder_bumps,
            fixed: [interface_index, implementation_index, interface_version, implementation_version],
            chain: args.chain_len.first(rest).ok_or(RegistryError::WrongNestedIntent)?,
        };

        let span = span::from_indexed(&built, rest)?;
        let form_hash = message_form_hash(&span)?;
        let checked_by = CheckedBy::Intent(args.intent);
        let output_of = |checked_by: &CheckedBy<'_>| intent_output(&form_hash, checked_by).map_err(refused);
        let checks = match output_of(&checked_by)? == *output {
            true => NestedChecks::Own,
            false => {
                require!(output_of(&CheckedBy::Nothing)? == *output, RegistryError::OutputIntentDiffers);
                require!(context.unchecked == UncheckedOutputs::Allowed, RegistryError::UncheckedOutput);

                NestedChecks::Nothing
            }
        };
        let shown = Shown { names: context.names, checks, program_data: context.program_data, scope: context.scope };

        Ok(part.check(&span, rest, rent_payer, shown)?.nested_text())
    }
}

/// The intent whose instructions an output intent holds. Its two indexes and two versions, its implementation's table and a builder's last round.
pub(crate) struct Part<'a> {
    pub(crate) intent: &'a [u8],
    pub(crate) outputs: &'a [u8],
    pub(crate) bumps: &'a [u8],
    pub(crate) builder_bumps: &'a [u8],
    pub(crate) fixed: [&'a AccountView; 4],
    pub(crate) chain: &'a [AccountView],
}

/// How an output intent's text shows: with the outer message's names, and what checks its instructions
/// when they run, as its intent output binds it.
#[derive(Clone, Copy)]
pub(crate) struct Shown<'n> {
    pub(crate) names: &'n [Name],
    pub(crate) checks: NestedChecks,
    pub(crate) program_data: &'n [AccountView],
    pub(crate) scope: Option<&'n Scope<'n>>,
}

impl Part<'_> {
    /// Checks `built` against what the part builds, and renders the part's nested part as `shown`
    /// says. `accounts` are the accounts that the instructions index.
    pub(crate) fn check(
        &self,
        built: &[SpanInstruction<'_>],
        accounts: &[AccountView],
        rent_payer: &AccountView,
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

        let chain = PassedAccounts::borrow(self.chain)?;
        resolve(&mut recipe, &chain)?;

        let signer_inputs = super::signer_inputs(&recipe)?;
        let check = SpanCheck {
            recipe: &recipe,
            signer_inputs: &signer_inputs,
            chain: &chain,
            rent_payer,
            stated_build: &[],
            outputs: self.outputs,
            builder_approval: BuilderApproval { pin, program_data: shown.program_data },
        };
        check.check(built, SpanKind::OutputIntent)?;

        let values = Values {
            recipe: &recipe,
            chain: &PassedAccounts::borrow(accounts)?,
            outputs: self.outputs,
            intents: &[],
            stated_intent: None,
            names: shown.names,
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
    use anchor_lang::{wincode, BORSH_CONFIG};

    use super::*;

    #[test]
    fn signed_text_policy_has_the_inner_intent_discriminator() {
        use intents_spec::invocation::verify_args::{INNER_PREVIEW_SIGNED_TEXT_POLICY, INNER_SIGNED_TEXT_POLICY};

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

    #[test]
    fn the_stated_build_keeps_its_borsh_length() {
        let stated = Some(StatedArgsV1 { build: &[7, 8] });

        assert_eq!(stated_build(stated).unwrap(), [2, 0, 0, 0, 7, 8]);
        assert_eq!(stated_indexes(stated), 2);
        assert!(stated_build(None).unwrap().is_empty());
        assert_eq!(stated_indexes(None), 0);
    }
}
