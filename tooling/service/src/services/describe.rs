//! Names in place of positions, for the sentences that the service writes about a document: each
//! `applies` check, and the recipe kind.

use intents_client::json::base58;
use intents_spec::layout::ImplementationAddresses;
use intents_spec::wire::AppliesV1;
use intents_spec::{
    Applies, AppliesKind, Implementation, Index, Interface, PayerRole, RecipeKind, SpecError, ValueRef,
};

/// The names that a template's positions stand for.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub inputs: Vec<String>,
    /// The implementation's own inputs, which JSON also names `{inputs.<name>}`.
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
    fn reference(&self, value: ValueRef) -> String {
        let named = |names: &[String], scope: &str, index: u8| {
            names
                .get(usize::from(index))
                .map_or_else(|| format!("{{{scope}.{index}}}"), |name| format!("{{{scope}.{name}}}"))
        };

        match value {
            ValueRef::Input(input) => named(&self.inputs, "inputs", input.into()),
            ValueRef::ImplementationInput(input) => named(&self.implementation_inputs, "inputs", input.into()),
            ValueRef::Output(output) => named(&self.outputs, "outputs", output.into()),
            ValueRef::Payer(PayerRole::Fee) => "{payers.fee}".to_owned(),
            ValueRef::Payer(PayerRole::Rent) => "{payers.rent}".to_owned(),
            ValueRef::Account(account) => named(&self.accounts, "accounts", account.into()),
            ValueRef::Address(address) => format!("{{addresses.{}}}", u8::from(address)),
            ValueRef::ImplementationAddress(address) => format!("{{addresses.{}}}", u8::from(address)),
            ValueRef::Literal(literal) => format!("{{literals.{}}}", u8::from(literal)),
            ValueRef::ImplementationLiteral(literal) => format!("{{literals.{}}}", u8::from(literal)),
            ValueRef::IntentInterface(input) | ValueRef::IntentImplementation(input) => {
                format!("{{value {}}}", u8::from(input))
            }
            ValueRef::None(_) | ValueRef::Bumps(_) | ValueRef::StatedBuild(_) => "{value 0}".to_owned(),
        }
    }
}

/// One `applies` check as a sentence, such as `{inputs.mint} is owned by Tokenkeg…`.
pub fn applies_text(view: &Implementation<'_>, applies: &AppliesV1, names: &Names) -> Result<String, SpecError> {
    let applies = applies.applies()?;
    let subject = names.reference(applies.subject());
    let address = |index: Index<ImplementationAddresses>| {
        view.implementation_addresses()
            .map(|addresses| addresses.get(usize::from(index)).map_or_else(|| "an unknown address".to_owned(), base58))
    };

    Ok(match applies {
        Applies::Owner { owner, discriminator, .. } if discriminator.len > 0 => {
            format!("{subject} is owned by {} and has its discriminator", address(owner)?)
        }
        Applies::Owner { owner, .. } => format!("{subject} is owned by {}", address(owner)?),
        Applies::InputPresent { .. } => format!("{subject} is present"),
        Applies::InputAbsent { .. } => format!("{subject} is absent"),
        Applies::InputEquals { address: equals, .. } => format!("{subject} is {}", address(equals)?),
        Applies::InputNotEquals { address: equals, .. } => format!("{subject} is not {}", address(equals)?),
        Applies::InputAtLeast { bound, .. } => format!("{subject} is at least {} base units", bound.get()),
        Applies::HasExtension { owner, extension, .. } => {
            format!("{subject} is owned by {} and holds {}", address(owner)?, extension_name(extension.get()))
        }
        Applies::LacksExtension { owner, extension, .. } => {
            format!("{subject} is owned by {} and does not hold {}", address(owner)?, extension_name(extension.get()))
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
        AppliesKind::InputPresent => format!("{implementation} needs the {input}"),
        AppliesKind::InputAbsent => format!("{implementation} takes no {input}"),
        AppliesKind::InputEquals | AppliesKind::InputNotEquals => {
            format!("{implementation} does not take this {input}")
        }
        AppliesKind::InputAtLeast => format!("the {input} is less than {implementation} takes"),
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
fn extension_name(extension: u16) -> String {
    let name = intents_spec::token::EXTENSION_TYPES.iter().find(|(_, known)| *known == extension);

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
