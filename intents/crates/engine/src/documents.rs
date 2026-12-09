use sdp_intents_spec::wire::{AppliesV1, SegmentV1};
use sdp_intents_spec::{
    AddressSource, AppliesKind, Implementation, Intent, Interface, RecipeKind, Segment, ValueRef, ValueSource,
};

use crate::borsh::{is_value, unsigned};
use crate::{EngineError, Payers};

/// Which input checks of `applies` a bind runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    All,
    /// The registry's intent has its private inputs blanked, so no hint on one holds anything.
    Public,
    /// The amounts are placeholders, as when a client finds the mint of an amount before it knows
    /// its decimals, so no `atLeast` or `atMost` runs.
    Unbounded,
}

/// The documents of one intent, after the checks that need no account data.
#[derive(Clone, Copy)]
pub(crate) struct Documents<'a> {
    pub(crate) interface: Interface<'a>,
    pub(crate) implementation: Implementation<'a>,
    pub(crate) intent: Intent<'a>,
    pub(crate) payers: Payers<'a>,
}

impl<'a> Documents<'a> {
    /// The checks of `Recipe::bind`.
    /// `blanked` is the registry's: the intent's private inputs are blanked, so no `applies` hint
    /// on one holds anything.
    pub(crate) fn bind(
        interface: Interface<'a>,
        implementation: Implementation<'a>,
        intent: Intent<'a>,
        payers: Payers<'a>,
        checked: Checked,
    ) -> Result<Self, EngineError> {
        let documents = Self { interface, implementation, intent, payers };

        if intent.interface() != interface.id() || intent.implementation() != implementation.id() {
            return Err(EngineError::WrongDocument);
        }

        documents.check_implements()?;
        documents.check_read()?;
        documents.check_inputs()?;

        let private = match checked {
            Checked::Public => implementation.private_inputs()?,
            Checked::All | Checked::Unbounded => 0,
        };
        let bounded = |applies: &AppliesV1| AppliesKind::try_from(applies.kind).is_ok_and(AppliesKind::is_bound);
        documents
            .implementation
            .applies()?
            .iter()
            .zip(0u8..)
            .filter(|(applies, _)| !reads_private(applies, private))
            .filter(|(applies, _)| checked != Checked::Unbounded || !bounded(applies))
            .try_for_each(|(applies, index)| documents.check_applies(applies, index))?;

        Ok(documents)
    }

    /// The accounts of the implementation that are program addresses, PDAs and ATAs, in implementation order.
    pub(crate) fn program_addresses(&self) -> Result<crate::resolve::AccountSet, EngineError> {
        let accounts = self.implementation.accounts()?;

        accounts.iter().zip(0u8..).try_fold(crate::resolve::AccountSet::default(), |mut set, (account, index)| {
            if matches!(account.address()?, AddressSource::Pda { .. } | AddressSource::Ata { .. }) {
                set.insert(index);
            }

            Ok(set)
        })
    }

    fn check_implements(&self) -> Result<(), EngineError> {
        let implements = self.implementation.implements();
        let interface = self.interface.id();
        let lowest = (implements.version.minor.get(), implements.version.patch.get());
        let defined = (interface.version.minor.get(), interface.version.patch.get());

        let same_interface = implements.publisher == interface.publisher && implements.name_hash == interface.name_hash;
        let covered = implements.version.major == interface.version.major && lowest <= defined;

        if !same_interface || !covered {
            return Err(EngineError::WrongInterface);
        }

        Ok(())
    }

    /// A read interface takes a read, a builder, or an endpoint that returns outputs, and no other
    /// interface takes a read. A static read states one output for each output of the interface, each of a type with a
    /// fixed size, and an absent value of that size or none.
    fn check_read(&self) -> Result<(), EngineError> {
        let recipe = self.implementation.recipe()?;
        let read_recipe = matches!(recipe, RecipeKind::Read | RecipeKind::RemoteOutputs);
        let fits = match self.interface.is_read() {
            true => read_recipe || recipe == RecipeKind::Program,
            false => !read_recipe,
        };

        if !fits {
            return Err(EngineError::ReadRecipe);
        }

        if recipe != RecipeKind::Read {
            return Ok(());
        }

        let outputs = self.interface.outputs()?;
        let reads = self.implementation.read_outputs()?;
        let computed = self.implementation.computed_outputs()?;

        if !computed.is_empty() {
            return match computed.len() == outputs.len() && self.fixed_outputs()? {
                true => Ok(()),
                false => Err(EngineError::ReadRecipe),
            };
        }

        if outputs.len() != reads.len() {
            return Err(EngineError::ReadRecipe);
        }

        outputs.iter().zip(reads).try_for_each(|(output, read)| {
            let len = output.value_type()?.fixed_len().ok_or(EngineError::ReadRecipe)?;
            let absent = self.implementation.text(read.absent)?.len();

            match absent == 0 || absent == len {
                true => Ok(()),
                false => Err(EngineError::ReadRecipe),
            }
        })
    }

    /// A computed output is an unsigned integer or a key, which a node's value fits.
    fn fixed_outputs(&self) -> Result<bool, EngineError> {
        self.interface.outputs()?.iter().try_fold(true, |fits, output| {
            let value_type = output.value_type()?;
            let scalar = value_type.base.is_unsigned()
                || matches!(value_type.base, sdp_intents_spec::BaseType::Address | sdp_intents_spec::BaseType::Mint);

            Ok(fits && !value_type.array && scalar)
        })
    }

    fn check_inputs(&self) -> Result<(), EngineError> {
        let inputs = self.interface.inputs()?;

        if self.intent.inputs()?.len() != inputs.len() {
            return Err(EngineError::WrongDocument);
        }

        let used = self.used_inputs()?;

        inputs.iter().zip(0u8..).try_for_each(|(input, index)| {
            let bytes = self.intent.input(index)?;

            if !is_value(input.value_type()?, input.optional(), bytes) {
                return Err(EngineError::BadInput { input: index });
            }

            let present = !input.optional() || bytes.first() == Some(&1);

            if present && input.optional() && !used.contains(index) {
                return Err(EngineError::UnusedInput { input: index });
            }

            Ok(())
        })
    }

    fn check_applies(&self, applies: &AppliesV1, index: u8) -> Result<(), EngineError> {
        let value = ValueRef::try_from(applies.value)?;
        let optional = |input: u8| -> Result<bool, EngineError> {
            let inputs = self.interface.inputs()?;

            Ok(inputs.get(usize::from(input)).ok_or(EngineError::BadInput { input })?.optional())
        };
        let present_value = |input: u8| -> Result<Option<&[u8]>, EngineError> {
            let bytes = self.intent.input(input)?;

            Ok(if optional(input)? { bytes.strip_prefix(&[1]) } else { Some(bytes) })
        };
        let expected = || self.implementation.addresses().map(|addresses| addresses.get(usize::from(applies.owner)));
        let integer = |input: u8| -> Result<Option<u128>, EngineError> {
            let inputs = self.interface.inputs()?;
            let value_type = inputs.get(usize::from(input)).ok_or(EngineError::BadInput { input })?.value_type()?;
            let value = present_value(input)?;

            Ok(value.filter(|_| !value_type.array).and_then(|bytes| unsigned(value_type.base, bytes)))
        };

        let holds = match AppliesKind::try_from(applies.kind)? {
            // An account hint needs account data, so `Recipe::resolve` checks it.
            AppliesKind::Owner | AppliesKind::HasExtension | AppliesKind::LacksExtension => true,
            AppliesKind::InputPresent => !optional(value.index)? || self.intent.input(value.index)?.first() == Some(&1),
            AppliesKind::InputAbsent => optional(value.index)? && self.intent.input(value.index)? == [0],
            AppliesKind::InputEquals => {
                let value = present_value(value.index)?;

                expected()?.is_some_and(|expected| value == Some(&expected.0[..]))
            }
            AppliesKind::InputNotEquals => {
                let value = present_value(value.index)?;

                expected()?.is_some_and(|expected| value != Some(&expected.0[..]))
            }
            AppliesKind::InputAtLeast => {
                integer(value.index)?.is_some_and(|value| value >= u128::from(applies.bound()))
            }
            AppliesKind::InputAtMost => integer(value.index)?.is_some_and(|value| value <= u128::from(applies.bound())),
        };

        if !holds {
            return Err(EngineError::AppliesFailed { applies: index });
        }

        Ok(())
    }

    /// The inputs that an account source, a seed, a data segment, or a computed node of the recipe
    /// reads.
    fn used_inputs(&self) -> Result<InputSet, EngineError> {
        let mut used = InputSet::default();

        let remote = matches!(
            self.implementation.recipe()?,
            RecipeKind::Remote | RecipeKind::RemoteTransaction | RecipeKind::RemoteOutputs
        );

        if remote {
            return Ok(InputSet::ALL);
        }

        for account in self.implementation.accounts()? {
            match account.address()? {
                AddressSource::Value(value) => used.add(value),
                AddressSource::Pda { program, seeds } => {
                    used.add(program);
                    self.implementation.seeds(seeds)?.iter().try_for_each(|seed| used.add_segment(seed))?;
                }
                AddressSource::Ata { owner, mint, token_program } => {
                    [owner, mint, token_program].into_iter().for_each(|value| used.add(value))
                }
                AddressSource::Static { .. } | AddressSource::AccountBytes { .. } => {}
            }
        }

        for instruction in self.implementation.instructions()? {
            self.implementation
                .instruction_segments(instruction)?
                .iter()
                .try_for_each(|segment| used.add_segment(segment))?;
        }

        for node in self.implementation.compute_nodes()? {
            if let sdp_intents_spec::ComputeNode::Value(value) = node.node()? {
                used.add(value);
            }
        }

        Ok(used)
    }
}

/// A set of input indexes. An interface has at most 16 inputs.
#[derive(Clone, Copy, Default)]
struct InputSet(u16);

impl InputSet {
    /// A remote endpoint receives every input.
    const ALL: Self = Self(u16::MAX);

    fn add(&mut self, value: ValueRef) {
        if value.source == ValueSource::Input {
            self.0 |= 1u16.checked_shl(u32::from(value.index)).unwrap_or(0);
        }
    }

    fn add_segment(&mut self, segment: &SegmentV1) -> Result<(), EngineError> {
        if let Segment::Reference { value, .. } = segment.decode()? {
            self.add(value);
        }

        Ok(())
    }

    fn contains(self, index: u8) -> bool {
        self.0 & 1u16.checked_shl(u32::from(index)).unwrap_or(0) != 0
    }
}

/// Whether the hint reads an input that `private` marks.
fn reads_private(applies: &AppliesV1, private: u64) -> bool {
    ValueRef::try_from(applies.value).is_ok_and(|value| crate::private::is_private(value, private))
}

#[cfg(test)]
mod tests {
    use sdp_intents_spec::{Address, Implementation, Intent, Interface};

    use super::*;
    use crate::test_support::*;

    fn edit(text: &str, from: &str, to: &str) -> String {
        assert_eq!(text.matches(from).count(), 1, "`{from}` must occur once");

        text.replace(from, to)
    }

    #[test]
    fn binds_each_example() {
        assert!(Compiled::compile(SYSTEM_TRANSFER, INTENT_SYSTEM_TRANSFER).recipe().is_ok());
        assert!(Compiled::compile(SPL_TOKEN_TRANSFER, INTENT_SPL_TRANSFER).recipe().is_ok());
        assert!(Compiled::compile(TOKEN_2022_TRANSFER, INTENT_TOKEN_2022_TRANSFER).recipe().is_ok());
    }

    #[test]
    fn refuses_a_memo_that_the_recipe_does_not_read() {
        let intent = edit(INTENT_SPL_TRANSFER, r#""memo": null"#, r#""memo": "invoice 7""#);

        assert_eq!(
            Compiled::compile(SPL_TOKEN_TRANSFER, &intent).recipe().err(),
            Some(EngineError::UnusedInput { input: 4 })
        );
    }

    #[test]
    fn a_memo_that_the_builder_reads_is_allowed() {
        let intent = edit(INTENT_TOKEN_2022_TRANSFER, r#""memo": null"#, r#""memo": "invoice 7""#);

        assert!(Compiled::compile(TOKEN_2022_TRANSFER, &intent).recipe().is_ok());
    }

    #[test]
    fn refuses_a_sol_transfer_of_another_mint() {
        let intent = edit(INTENT_SYSTEM_TRANSFER, "\"11111111111111111111111111111111\"", &format!("\"{USDC}\""));

        assert_eq!(
            Compiled::compile(SYSTEM_TRANSFER, &intent).recipe().err(),
            Some(EngineError::AppliesFailed { applies: 0 })
        );
    }

    #[test]
    fn refuses_an_intent_for_another_implementation() {
        let spl = Compiled::compile(SPL_TOKEN_TRANSFER, INTENT_SPL_TRANSFER);
        let system = Compiled::compile(SYSTEM_TRANSFER, INTENT_SYSTEM_TRANSFER);

        let bound = crate::Recipe::bind(
            Interface::parse(&spl.interface).unwrap(),
            Implementation::parse(&system.implementation).unwrap(),
            Intent::parse(&spl.intent).unwrap(),
            Payers { fee: &Address([1; 32]), rent: &Address([1; 32]) },
            Checked::All,
        );

        assert_eq!(bound.err(), Some(EngineError::WrongDocument));
    }
}
