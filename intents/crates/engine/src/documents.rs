use sdp_intents_spec::wire::{AppliesV1, InputV1, SegmentV1};
use sdp_intents_spec::{
    AddressSource, AppliesKind, Implementation, InputSchema, Intent, Interface, RecipeKind, Segment, ValueRef,
    ValueSource,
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

/// An input's declaration and the borsh bytes that the intent holds for it. `position` is its
/// place in the intent.
#[derive(Clone, Copy)]
pub(crate) struct HeldInput<'a> {
    pub(crate) declaration: &'a InputV1,
    pub(crate) bytes: &'a [u8],
    pub(crate) position: u8,
}

impl<'a> HeldInput<'a> {
    /// The value without its option tag, or `None` when an optional input is absent.
    pub(crate) fn present(&self) -> Option<&'a [u8]> {
        match self.declaration.optional() {
            true => self.bytes.strip_prefix(&[1]),
            false => Some(self.bytes),
        }
    }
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

    pub(crate) fn schema(&self) -> InputSchema<'a> {
        InputSchema::new(self.interface, self.implementation)
    }

    /// The input of the interface or of the implementation that `value` names.
    pub(crate) fn input(&self, value: ValueRef) -> Result<HeldInput<'a>, EngineError> {
        let field = self.schema().field(value).map_err(|_| EngineError::BadInput { input: value.index })?;
        let bytes = self.intent.input(field.position)?;

        Ok(HeldInput { declaration: field.declaration, bytes, position: field.position })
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

    /// The intent holds one value of the declared type for each input of the interface and of the
    /// implementation. An optional input that the intent states is one that the recipe reads.
    fn check_inputs(&self) -> Result<(), EngineError> {
        let schema = self.schema();
        schema.check_intent(&self.intent).map_err(|_| EngineError::WrongDocument)?;
        schema.check_names().map_err(|_| EngineError::WrongDocument)?;

        let used = self.used_inputs()?;

        schema.references()?.try_for_each(|value| {
            let input = self.input(value)?;
            let optional = input.declaration.optional();

            if !is_value(input.declaration.value_type()?, optional, input.bytes) {
                return Err(EngineError::BadInput { input: input.position });
            }

            if optional && input.bytes.first() == Some(&1) && !used.contains(value) {
                return Err(EngineError::UnusedInput { input: input.position });
            }

            Ok(())
        })
    }

    fn check_applies(&self, applies: &AppliesV1, index: u8) -> Result<(), EngineError> {
        let value = ValueRef::try_from(applies.value)?;
        let expected = || self.implementation.addresses().map(|addresses| addresses.get(usize::from(applies.owner)));
        let integer = || -> Result<Option<u128>, EngineError> {
            let input = self.input(value)?;
            let value_type = input.declaration.value_type()?;

            Ok(input.present().filter(|_| !value_type.array).and_then(|bytes| unsigned(value_type.base, bytes)))
        };

        let holds = match AppliesKind::try_from(applies.kind)? {
            // An account hint needs account data, so `Recipe::resolve` checks it.
            AppliesKind::Owner
            | AppliesKind::HasExtension
            | AppliesKind::LacksExtension
            | AppliesKind::OptionEquals => true,
            AppliesKind::InputPresent => self.input(value)?.present().is_some(),
            AppliesKind::InputAbsent => {
                let input = self.input(value)?;

                input.declaration.optional() && input.bytes == [0]
            }
            AppliesKind::InputEquals => {
                let present = self.input(value)?.present();

                expected()?.is_some_and(|expected| present == Some(&expected.0[..]))
            }
            AppliesKind::InputNotEquals => {
                let present = self.input(value)?.present();

                expected()?.is_some_and(|expected| present != Some(&expected.0[..]))
            }
            AppliesKind::InputAtLeast => integer()?.is_some_and(|value| value >= u128::from(applies.bound())),
            AppliesKind::InputAtMost => integer()?.is_some_and(|value| value <= u128::from(applies.bound())),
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

/// The inputs of the interface and of the implementation that the recipe reads. The limits keep
/// each table within 64 inputs.
#[derive(Clone, Copy, Default)]
struct InputSet {
    interface: u64,
    implementation: u64,
}

impl InputSet {
    /// A remote endpoint receives every input.
    const ALL: Self = Self { interface: u64::MAX, implementation: u64::MAX };

    fn bit(index: u8) -> u64 {
        1u64.checked_shl(u32::from(index)).unwrap_or(0)
    }

    fn add(&mut self, value: ValueRef) {
        let bit = Self::bit(value.index);

        match value.source {
            ValueSource::Input => self.interface |= bit,
            ValueSource::ImplementationInput => self.implementation |= bit,
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => {}
        }
    }

    fn add_segment(&mut self, segment: &SegmentV1) -> Result<(), EngineError> {
        if let Segment::Reference { value, .. } = segment.decode()? {
            self.add(value);
        }

        Ok(())
    }

    fn contains(self, value: ValueRef) -> bool {
        let bits = match value.source {
            ValueSource::Input => self.interface,
            ValueSource::ImplementationInput => self.implementation,
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => 0,
        };

        bits & Self::bit(value.index) != 0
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

    const POOL: &str = "75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE";

    /// The intent holds the pool after the interface's inputs, and the recipe reads it as an
    /// account.
    #[test]
    fn binds_an_own_input_after_the_interface_inputs() {
        let compiled = Compiled::with_own_input(&own_input_fixture("intent"));
        let recipe = compiled.recipe().unwrap();
        let mut chain = MapChain::default();
        assert_eq!(recipe.schema().len(), Ok(6));

        let resolved = resolve_with_fetches(recipe, &mut chain, &MapChain::default());
        let instructions: Vec<_> = resolved.recipe.instructions(&chain).unwrap().map(Result::unwrap).collect();
        let accounts = accounts_of(instructions.first().unwrap());
        assert_eq!(accounts.get(2).map(|account| *account.address), Some(address(POOL)));
    }

    #[test]
    fn refuses_an_absent_own_input_that_the_recipe_requires() {
        let intent = edit(&own_input_fixture("intent"), &format!(",\n    \"pool\": \"{POOL}\""), "");

        assert_eq!(Compiled::with_own_input(&intent).recipe().err(), Some(EngineError::AppliesFailed { applies: 2 }));
    }

    /// An intent compiled against a version without the pool holds one value too few.
    #[test]
    fn refuses_an_intent_without_the_own_inputs() {
        let compiled = Compiled::with_own_input(&own_input_fixture("intent"));
        let without_pool = own_input_fixture("transfer-without-pool");
        let intent = edit(&own_input_fixture("intent"), &format!(",\n    \"pool\": \"{POOL}\""), "");
        let short = Compiled::compile(&without_pool, &intent);

        let bound = crate::Recipe::parse(
            &compiled.interface,
            &compiled.implementation,
            &short.intent,
            Payers { fee: &Address([1; 32]), rent: &Address([1; 32]) },
        );

        assert_eq!(Intent::parse(&short.intent).unwrap().inputs().unwrap().len(), 5);
        assert_eq!(bound.err(), Some(EngineError::WrongDocument));
    }

    /// A flow binds only the step interface's inputs. A later version of a step's implementation
    /// that adds an input of its own gives a step intent that the flow cannot bind.
    #[test]
    fn a_flow_step_refuses_an_implementation_with_own_inputs() {
        use sdp_intents_spec::{check_step_binding, BindingError, StepBinding};

        let mut catalog = sdp_intents_compiler::Catalog::default().with_publisher("chewing.glass", Address([7; 32]));
        catalog.compile_interface(TOKEN_TRANSFER).unwrap();
        catalog.compile_interface(&own_input_fixture("flow-interface")).unwrap();
        catalog.compile_interface(&own_input_fixture("route-interface")).unwrap();
        catalog.compile_implementation(&own_input_fixture("route")).unwrap();
        catalog.compile_implementation(&own_input_fixture("transfer-without-pool")).unwrap();
        let flow = catalog.compile_implementation(&own_input_fixture("flow")).unwrap().bytes.clone();
        let flow_intent = catalog.compile_intent(&own_input_fixture("flow-intent")).unwrap().bytes;

        let later = edit(&own_input_fixture("transfer"), r#""version": "1.0.0""#, r#""version": "1.1.0""#);
        catalog.compile_implementation(&later).unwrap();
        let with_pool = edit(&own_input_fixture("intent"), "test.pool.transfer@^1", "test.pool.transfer@1.1.0");
        let with_pool = catalog.compile_intent(&with_pool).unwrap().bytes;
        let plain = edit(&own_input_fixture("intent"), &format!(",\n    \"pool\": \"{POOL}\""), "");
        let plain =
            catalog.compile_intent(&edit(&plain, "test.pool.transfer@^1", "test.pool.transfer@1.0.0")).unwrap().bytes;

        let payer = Address([1; 32]);
        let binding = StepBinding {
            flow: Implementation::parse(&flow).unwrap(),
            flow_intent: Intent::parse(&flow_intent).unwrap(),
            step: 0,
            recovery: false,
            fee_payer: &payer,
            rent_payer: &payer,
            blanked: 0,
        };

        assert_eq!(check_step_binding(&binding, &Intent::parse(&plain).unwrap()), Ok(()));
        assert_eq!(check_step_binding(&binding, &Intent::parse(&with_pool).unwrap()), Err(BindingError::StepOwnInputs));
    }
}
