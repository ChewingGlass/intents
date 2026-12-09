//! Names in place of positions, for the sentences that the service writes about a document: each
//! `applies` check, and the recipe kind.

use sdp_intents_client::json::base58;
use sdp_intents_spec::wire::AppliesV1;
use sdp_intents_spec::{AppliesKind, Implementation, Interface, RecipeKind, SpecError, ValueRef, ValueSource};

/// The names that a template's positions stand for.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub inputs: Vec<String>,
    /// The implementation's own inputs (spec 1.14), which JSON also names `{inputs.<name>}`.
    pub implementation_inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub accounts: Vec<String>,
}

impl Names {
    pub fn of_interface(view: &Interface<'_>) -> Result<Self, SpecError> {
        let text = |name| view.text(name).map(|bytes| String::from_utf8_lossy(bytes).into_owned());

        Ok(Self {
            inputs: view.inputs()?.iter().map(|input| text(input.name)).collect::<Result<_, _>>()?,
            implementation_inputs: Vec::new(),
            outputs: view.outputs()?.iter().map(|output| text(output.name)).collect::<Result<_, _>>()?,
            accounts: Vec::new(),
        })
    }

    /// The names with the accounts and the own inputs of `view`.
    pub fn with_accounts(mut self, view: &Implementation<'_>) -> Result<Self, SpecError> {
        let text = |name| view.text(name).map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        self.accounts = view.accounts()?.iter().map(|account| text(account.name)).collect::<Result<_, _>>()?;
        self.implementation_inputs =
            view.implementation_inputs()?.iter().map(|input| text(input.name)).collect::<Result<_, _>>()?;

        Ok(self)
    }

    /// A reference as the JSON form writes it, such as `{inputs.mint}`.
    fn reference(&self, source: ValueSource, index: u8) -> String {
        let named = |names: &[String], scope: &str| {
            names
                .get(usize::from(index))
                .map_or_else(|| format!("{{{scope}.{index}}}"), |name| format!("{{{scope}.{name}}}"))
        };

        match source {
            ValueSource::Input => named(&self.inputs, "inputs"),
            ValueSource::ImplementationInput => named(&self.implementation_inputs, "inputs"),
            ValueSource::Output => named(&self.outputs, "outputs"),
            ValueSource::Payer if index == 0 => "{payers.fee}".to_owned(),
            ValueSource::Payer => "{payers.rent}".to_owned(),
            ValueSource::Account => named(&self.accounts, "accounts"),
            ValueSource::Address => format!("{{addresses.{index}}}"),
            ValueSource::Literal => format!("{{literals.{index}}}"),
            ValueSource::None
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => format!("{{value {index}}}"),
        }
    }
}

/// One `applies` check as a sentence, such as `{inputs.mint} is owned by Tokenkeg…`.
pub fn applies_text(view: &Implementation<'_>, applies: &AppliesV1, names: &Names) -> Result<String, SpecError> {
    let value = ValueRef::try_from(applies.value)?;
    let subject = names.reference(value.source, value.index);
    let address = |index: u8| {
        view.addresses()
            .map(|addresses| addresses.get(usize::from(index)).map_or_else(|| "an unknown address".to_owned(), base58))
    };

    Ok(match AppliesKind::try_from(applies.kind)? {
        AppliesKind::Owner if applies.discriminator_len > 0 => {
            format!("{subject} is owned by {} and has its discriminator", address(applies.owner)?)
        }
        AppliesKind::Owner => format!("{subject} is owned by {}", address(applies.owner)?),
        AppliesKind::InputPresent => format!("{subject} is present"),
        AppliesKind::InputAbsent => format!("{subject} is absent"),
        AppliesKind::InputEquals => format!("{subject} is {}", address(applies.owner)?),
        AppliesKind::InputNotEquals => format!("{subject} is not {}", address(applies.owner)?),
        AppliesKind::InputAtLeast => format!("{subject} is at least {} base units", applies.bound()),
        AppliesKind::InputAtMost => format!("{subject} is at most {} base units", applies.bound()),
        AppliesKind::HasExtension => {
            format!("{subject} is owned by {} and holds {}", address(applies.owner)?, extension(applies))
        }
        AppliesKind::LacksExtension => {
            format!("{subject} is owned by {} and does not hold {}", address(applies.owner)?, extension(applies))
        }
        AppliesKind::OptionEquals => {
            let check = applies.option_equals()?;
            let input = names.reference(check.input.source, check.input.index);

            format!("{subject} is owned by {} and holds {input} at byte {}", address(applies.owner)?, check.offset)
        }
    })
}

/// A sentence for a person about a failed `applies` check that states no message, such as `the
/// mint is not an account that splToken.burn takes`. `input` names the input that the check reads.
pub fn unmet_text(kind: AppliesKind, input: &str, implementation: &str) -> String {
    let input = spoken(input);

    match kind {
        AppliesKind::Owner | AppliesKind::HasExtension | AppliesKind::LacksExtension => {
            format!("the {input} is not an account that {implementation} takes")
        }
        AppliesKind::OptionEquals => format!("the {input} names another authority than {implementation} takes"),
        AppliesKind::InputPresent => format!("{implementation} needs the {input}"),
        AppliesKind::InputAbsent => format!("{implementation} takes no {input}"),
        AppliesKind::InputEquals | AppliesKind::InputNotEquals => {
            format!("{implementation} does not take this {input}")
        }
        AppliesKind::InputAtLeast => format!("the {input} is less than {implementation} takes"),
        AppliesKind::InputAtMost => format!("the {input} is more than {implementation} takes"),
    }
}

/// A sentence for a person about a read whose `ensure` refuses the inputs that its condition names,
/// such as `kamino.lend.vault.deposit.quote does not take this asset`.
pub fn refused_inputs_text(implementation: &str, inputs: &[String]) -> String {
    match inputs {
        [] => format!("{implementation} refuses these inputs"),
        named => {
            let named: Vec<String> = named.iter().map(|input| format!("this {}", spoken(input))).collect();

            format!("{implementation} does not take {}", named.join(" with "))
        }
    }
}

/// `stakeAccount` as `stake account`.
fn spoken(name: &str) -> String {
    name.chars()
        .flat_map(|letter| match letter.is_ascii_uppercase() {
            true => vec![' ', letter.to_ascii_lowercase()],
            false => vec![letter],
        })
        .collect()
}

/// `chewing.glass/splToken.burn@1.0.3` as `splToken.burn`.
pub fn short_name(reference: &str) -> &str {
    let name = reference.split_once('/').map_or(reference, |(_, name)| name);

    name.split_once('@').map_or(name, |(name, _)| name)
}

/// The extension's name, such as `transferFeeConfig`, or its number for one that the spec does not
/// name.
fn extension(applies: &AppliesV1) -> String {
    let extension = applies.extension();
    let name = sdp_intents_spec::token::EXTENSION_TYPES.iter().find(|(_, known)| *known == extension);

    name.map_or_else(|| format!("extension {extension}"), |(name, _)| format!("the extension {name}"))
}

pub fn recipe_name(kind: RecipeKind) -> &'static str {
    match kind {
        RecipeKind::Static => "static",
        RecipeKind::Program => "program",
        RecipeKind::Remote => "remote",
        RecipeKind::RemoteTransaction => "remote transaction",
        RecipeKind::Shielded => "shielded",
        RecipeKind::Flow => "flow",
        RecipeKind::Read => "read",
        RecipeKind::RemoteOutputs => "remote outputs",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_without_a_message_reads_as_a_sentence() {
        assert_eq!(
            unmet_text(AppliesKind::Owner, "stakeAccount", short_name("chewing.glass/stakeProgram.deactivate@1.0.4")),
            "the stake account is not an account that stakeProgram.deactivate takes"
        );
        assert_eq!(
            unmet_text(AppliesKind::InputAbsent, "memo", "splToken.transfer"),
            "splToken.transfer takes no memo"
        );
    }

    #[test]
    fn a_refusing_read_names_the_inputs_of_its_condition() {
        let reference = "chewing.glass/kamino.lend.vault.deposit.quote@^1.1.2";
        let asset = ["asset".to_owned()];

        assert_eq!(
            refused_inputs_text(short_name(reference), &asset),
            "kamino.lend.vault.deposit.quote does not take this asset"
        );
        assert_eq!(refused_inputs_text("x.quote", &[]), "x.quote refuses these inputs");
    }
}
