use intents_spec::wire::{
    AppliesChecks, ImplementationAddresses, ImplementationInputs, IndexSet, Inputs, IntentInputs,
};
use intents_spec::{
    AddressSource, Applies, Implementation, Index, InputRef, InputSchema, Intent, Interface, RecipeKind, Segment,
    ValueRef,
};
use intents_spec::{InputV1, SegmentV1};

use crate::borsh::{is_value, unsigned};
use crate::hints::AccountChecks;
use crate::{EngineError, Payers};

/// Which input checks of `applies` a bind runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    All,
    /// The registry's intent has its private inputs blanked, so no check of `applies` reads one. An
    /// earlier step has yet to give the amount of each input in `unmeasured`.
    Public {
        unmeasured: IndexSet<Inputs>,
    },
    /// The amounts are placeholders, as when a client finds the mint of an amount before it knows
    /// its decimals, so no `atLeast` runs.
    Unbounded,
}

/// An input's declaration and the borsh bytes that the intent holds for it. `position` is its
/// place in the intent.
#[derive(Clone, Copy)]
pub(crate) struct HeldInput<'a> {
    pub(crate) declaration: &'a InputV1,
    pub(crate) bytes: &'a [u8],
    pub(crate) position: Index<IntentInputs>,
}

impl<'a> HeldInput<'a> {
    /// The value without its option tag, or `None` when an optional input is absent.
    #[inline]
    pub(crate) fn present(&self) -> Option<&'a [u8]> {
        self.declaration.present(self.bytes)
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

/// The documents after `Documents::bind`, and the indexes of the account checks that
/// `Documents::check_hints` runs once account data arrives.
pub(crate) struct BoundDocuments<'a> {
    pub(crate) documents: Documents<'a>,
    pub(crate) account_checks: AccountChecks,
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
    ) -> Result<BoundDocuments<'a>, EngineError> {
        let documents = Self { interface, implementation, intent, payers };

        if intent.interface() != interface.id() || intent.implementation() != implementation.id() {
            return Err(EngineError::WrongDocument);
        }

        documents.check_implements()?;
        documents.check_read()?;
        documents.check_inputs()?;

        let unknown = match checked {
            Checked::Public { unmeasured } => implementation.private_inputs()?.union(unmeasured),
            Checked::All | Checked::Unbounded => IndexSet::EMPTY,
        };
        let skips = |applies: Applies| {
            reads_unknown(applies, unknown)
                || (checked == Checked::Unbounded && matches!(applies, Applies::InputAtLeast { .. }))
        };
        let mut account_checks = AccountChecks::default();

        for (stored, index) in implementation.applies_checks()?.iter().zip((0u8..).map(Index::new)) {
            let applies = stored.applies()?;
            account_checks.record(applies, index);

            if !skips(applies) {
                documents.check_applies(applies, index)?;
            }
        }

        Ok(BoundDocuments { documents, account_checks })
    }

    pub(crate) fn schema(&self) -> InputSchema<'a> {
        InputSchema::new(self.interface, self.implementation)
    }

    /// The input of the interface or of the implementation that `value` names.
    #[inline]
    pub(crate) fn input(&self, value: ValueRef) -> Result<HeldInput<'a>, EngineError> {
        let field = self.schema().field(value)?;
        let bytes = self.intent.input(field.position)?;

        Ok(HeldInput { declaration: field.declaration, bytes, position: field.position })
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
    /// interface takes a read. A static read computes each output of the interface.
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

        let computed = self.implementation.computed_outputs()?;

        match computed.len() == self.interface.outputs()?.len() && self.fixed_outputs()? {
            true => Ok(()),
            false => Err(EngineError::ReadRecipe),
        }
    }

    /// A computed output is an unsigned integer or a key, which a node's value fits.
    fn fixed_outputs(&self) -> Result<bool, EngineError> {
        self.interface
            .outputs()?
            .iter()
            .try_fold(true, |fits, output| Ok(fits && output.value_type()?.is_unsigned_or_key()))
    }

    /// The intent holds one value of the declared type for each input of the interface and of the
    /// implementation. An optional input that the intent states is one that the recipe reads.
    fn check_inputs(&self) -> Result<(), EngineError> {
        self.schema().check_names().map_err(|_| EngineError::WrongDocument)?;

        let interface_inputs = self.interface.inputs()?;
        let implementation_inputs = self.implementation.implementation_inputs()?;
        let held = self.intent.intent_inputs()?;

        if held.len() != interface_inputs.len().saturating_add(implementation_inputs.len()) {
            return Err(EngineError::WrongDocument);
        }

        let pool = self.intent.pool()?;
        let mut used_inputs = None;

        // A loop, not a zip over a chain of the two declaration tables: 225 CU less per pass.
        for (position, text) in (0u8..).map(Index::new).zip(held) {
            let declaration = match usize::from(position).checked_sub(interface_inputs.len()) {
                None => interface_inputs.get(usize::from(position)),
                Some(own) => implementation_inputs.get(own),
            };
            let declaration = declaration.ok_or(EngineError::WrongDocument)?;
            let bytes = pool.text(*text)?;
            let optional = declaration.optional();

            if !is_value(declaration.value_type()?, optional, bytes) {
                return Err(EngineError::BadInput { input: position });
            }

            // Most intents state no optional input, so the recipe walk runs only for the first one.
            if optional && bytes.first() == Some(&1) {
                let used = match used_inputs {
                    Some(used) => used,
                    None => *used_inputs.insert(self.used_inputs()?),
                };

                if !used.contains(input_at(position, interface_inputs.len()).into()) {
                    return Err(EngineError::UnusedInput { input: position });
                }
            }
        }

        Ok(())
    }

    fn check_applies(&self, applies: Applies, index: Index<AppliesChecks>) -> Result<(), EngineError> {
        let address = |address: Index<ImplementationAddresses>| {
            self.implementation.implementation_addresses().map(|addresses| addresses.get(usize::from(address)))
        };
        let integer = |input: InputRef| -> Result<Option<u128>, EngineError> {
            let input = self.input(input.into())?;
            let value_type = input.declaration.value_type()?;

            Ok(input.present().filter(|_| !value_type.array).and_then(|bytes| unsigned(value_type.base, bytes)))
        };

        let holds = match applies {
            // An account hint needs account data, so `Recipe::resolve` checks it.
            Applies::Owner { .. } | Applies::HasExtension { .. } | Applies::LacksExtension { .. } => true,
            Applies::InputPresent { input, .. } => self.input(input.into())?.present().is_some(),
            Applies::InputAbsent { input, .. } => {
                let input = self.input(input.into())?;

                input.declaration.optional() && input.bytes == [0]
            }
            Applies::InputEquals { input, address: expected, .. } => {
                let present = self.input(input.into())?.present();

                address(expected)?.is_some_and(|expected| present == Some(&expected.0[..]))
            }
            Applies::InputNotEquals { input, address: expected, .. } => {
                let present = self.input(input.into())?.present();

                address(expected)?.is_some_and(|expected| present != Some(&expected.0[..]))
            }
            Applies::InputAtLeast { input, bound, .. } => {
                integer(input)?.is_some_and(|value| value >= u128::from(bound.get()))
            }
        };

        if !holds {
            return Err(EngineError::AppliesFailed { applies: index });
        }

        Ok(())
    }

    /// Refuses an interface input at or past `implements_inputs`, the input count of the version
    /// that the implementation implements, when the intent states it or the recipe reads it. A later
    /// minor adds such an input, and the message prints none of them. `publish` refuses a recipe that
    /// reads one, and this check does not depend on it.
    pub(crate) fn check_implemented(&self, implements_inputs: u8) -> Result<(), EngineError> {
        let declared = self.interface.inputs()?.len();
        let added = (implements_inputs..).take(declared.saturating_sub(usize::from(implements_inputs)));
        let mut reads = None;

        added.map(|position| ValueRef::Input(Index::new(position))).try_for_each(|value| {
            let input = self.input(value)?;
            let read = match reads {
                Some(reads) => reads,
                None => *reads.insert(self.recipe_reads()?),
            };

            match input.present().is_none() && !read.contains(value) {
                true => Ok(()),
                false => Err(EngineError::AddedInput { input: input.position }),
            }
        })
    }

    /// The inputs that the recipe reads. A remote endpoint receives every input.
    fn used_inputs(&self) -> Result<InputSet, EngineError> {
        let remote = matches!(
            self.implementation.recipe()?,
            RecipeKind::Remote | RecipeKind::RemoteTransaction | RecipeKind::RemoteOutputs
        );

        match remote {
            true => Ok(InputSet::ALL),
            false => self.recipe_reads(),
        }
    }

    /// The inputs that an account source, a seed, a data segment, or a computed node of the recipe
    /// reads.
    fn recipe_reads(&self) -> Result<InputSet, EngineError> {
        let mut used = InputSet::default();

        for account in self.implementation.accounts()? {
            match account.address()? {
                AddressSource::Value { value, .. } => used.add(value)?,
                AddressSource::Pda { program, seeds, .. } => {
                    used.add(program)?;
                    self.implementation.seeds_in(seeds)?.iter().try_for_each(|seed| used.add_segment(seed))?;
                }
                AddressSource::Ata { owner, mint, token_program } => {
                    [owner, mint, token_program].into_iter().try_for_each(|value| used.add(value))?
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

        // Only a read recipe computes, and no program runs one, so a program never reads a node.
        #[cfg(not(target_os = "solana"))]
        for node in self.implementation.compute_nodes()? {
            if let intents_spec::ComputeNode::Value { value, .. } = node.node()? {
                used.add(value)?;
            }
        }

        Ok(used)
    }
}

/// The inputs of the interface and of the implementation that the recipe reads. The limits keep
/// each table within 64 inputs.
#[derive(Clone, Copy, Default)]
struct InputSet {
    interface: IndexSet<Inputs>,
    implementation: IndexSet<ImplementationInputs>,
}

impl InputSet {
    /// A remote endpoint receives every input.
    const ALL: Self = Self { interface: IndexSet::ALL, implementation: IndexSet::ALL };

    fn add(&mut self, value: ValueRef) -> Result<(), EngineError> {
        match value.input_ref() {
            Some(InputRef::Interface(input)) => self.interface = self.interface.with(input)?,
            Some(InputRef::Implementation(input)) => self.implementation = self.implementation.with(input)?,
            None => {}
        }

        Ok(())
    }

    fn add_segment(&mut self, segment: &SegmentV1) -> Result<(), EngineError> {
        match segment.decode()? {
            Segment::Reference { value, .. } => self.add(value),
            Segment::Literal { .. } | Segment::AccountBytes { .. } => Ok(()),
        }
    }

    fn contains(self, value: ValueRef) -> bool {
        match value.input_ref() {
            Some(InputRef::Interface(input)) => self.interface.contains(input),
            Some(InputRef::Implementation(input)) => self.implementation.contains(input),
            None => false,
        }
    }
}

/// The input whose value sits at `position` of the intent, which holds the values of the
/// `interface_inputs` inputs of the interface first.
fn input_at(position: Index<IntentInputs>, interface_inputs: usize) -> InputRef {
    let position = u8::from(position);
    let own = u8::try_from(interface_inputs).ok().and_then(|interface_inputs| position.checked_sub(interface_inputs));

    match own {
        Some(own) => InputRef::Implementation(Index::new(own)),
        None => InputRef::Interface(Index::new(position)),
    }
}

/// Whether the check reads an input that `unknown` marks.
fn reads_unknown(applies: Applies, unknown: IndexSet<Inputs>) -> bool {
    !unknown.is_empty() && crate::private::is_private(applies.subject(), unknown)
}

#[cfg(test)]
mod tests {
    use intents_spec::{Address, Implementation, Intent, Interface};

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
            Some(EngineError::UnusedInput { input: intents_spec::Index::new(4) })
        );
    }

    #[test]
    fn a_memo_that_the_builder_reads_is_allowed() {
        let intent = edit(INTENT_TOKEN_2022_TRANSFER, r#""memo": null"#, r#""memo": "invoice 7""#);

        assert!(Compiled::compile(TOKEN_2022_TRANSFER, &intent).recipe().is_ok());
    }

    /// `memo` is input 4. Against a version with four inputs, an intent may not state it and a
    /// recipe may not read it.
    #[test]
    fn refuses_an_input_that_the_implemented_version_does_not_declare() {
        let added = Some(EngineError::AddedInput { input: intents_spec::Index::new(4) });
        let spl = Compiled::compile(SPL_TOKEN_TRANSFER, INTENT_SPL_TRANSFER);
        assert_eq!(spl.recipe().unwrap().check_implemented(4), Ok(()));

        let unstated = Compiled::compile(TOKEN_2022_TRANSFER, INTENT_TOKEN_2022_TRANSFER);
        assert_eq!(unstated.recipe().unwrap().check_implemented(4).err(), added);

        let intent = edit(INTENT_TOKEN_2022_TRANSFER, r#""memo": null"#, r#""memo": "invoice 7""#);
        let stated = Compiled::compile(TOKEN_2022_TRANSFER, &intent);
        assert_eq!(stated.recipe().unwrap().check_implemented(4).err(), added);
        assert_eq!(stated.recipe().unwrap().check_implemented(5), Ok(()));
    }

    #[test]
    fn refuses_a_sol_transfer_of_another_mint() {
        let intent = edit(INTENT_SYSTEM_TRANSFER, "\"11111111111111111111111111111111\"", &format!("\"{USDC}\""));

        assert_eq!(
            Compiled::compile(SYSTEM_TRANSFER, &intent).recipe().err(),
            Some(EngineError::AppliesFailed { applies: intents_spec::Index::new(0) })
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

    #[test]
    fn places_the_own_inputs_after_the_interface_inputs() {
        assert_eq!(input_at(Index::new(4), 5), InputRef::Interface(Index::new(4)));
        assert_eq!(input_at(Index::new(5), 5), InputRef::Implementation(Index::new(0)));
        assert_eq!(input_at(Index::new(7), 5), InputRef::Implementation(Index::new(2)));
        assert_eq!(input_at(Index::new(255), 300), InputRef::Interface(Index::new(255)));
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

        assert_eq!(
            Compiled::with_own_input(&intent).recipe().err(),
            Some(EngineError::AppliesFailed { applies: intents_spec::Index::new(2) })
        );
    }

    /// An intent compiled against a version without the pool holds one value too few.
    #[test]
    fn refuses_an_intent_without_the_own_inputs() {
        let compiled = Compiled::with_own_input(&own_input_fixture("intent"));
        let without_pool = own_input_fixture("transfer-without-pool");
        let intent = edit(&own_input_fixture("intent"), &format!(",\n    \"pool\": \"{POOL}\""), "");
        let short = Compiled::of_routed_transfer(&without_pool, &intent);

        let bound = crate::Recipe::parse(
            &compiled.interface,
            &compiled.implementation,
            &short.intent,
            Payers { fee: &Address([1; 32]), rent: &Address([1; 32]) },
        );

        assert_eq!(Intent::parse(&short.intent).unwrap().intent_inputs().unwrap().len(), 5);
        assert_eq!(bound.err(), Some(EngineError::WrongDocument));
    }
}
