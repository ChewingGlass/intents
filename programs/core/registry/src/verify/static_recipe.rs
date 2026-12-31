//! A static recipe: the engine builds the instructions and binds the outputs.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{BuiltInstruction, Chain, EngineError, Recipe, TableAccount};

use crate::verify::registry::ResolvedRecipe;
use crate::verify::span::{SpanAccount, SpanInstruction};
use crate::verify::{collect_sized, collect_with_capacity, refused};

/// Whether `stated` holds the output addresses that the implementation binds, in borsh. Every
/// address resolves before the result, so a refused address fails first.
pub fn outputs_match(recipe: &Recipe<'_>, stated: &[u8]) -> Result<bool> {
    let count = recipe.interface().outputs().map_err(refused)?.len();
    let (chunks, rest) = stated.as_chunks::<32>();
    let mut chunks = chunks.iter();

    let mut addresses = (0u8..).take(count).map(intents_spec::Index::new).map(|output| recipe.output_address(output));
    let each_matches = addresses.try_fold(true, |matches, address| {
        Ok::<_, anchor_lang::Error>(matches & (chunks.next() == Some(&address.map_err(refused)?.0)))
    })?;

    Ok(each_matches && chunks.next().is_none() && rest.is_empty())
}

/// The implementation's instructions, each account with its built role.
pub fn build<C: Chain>(resolved: &ResolvedRecipe<'_>, chain: &C) -> Result<Vec<SpanInstruction<'static>>> {
    let recipe = resolved.recipe();
    let account = |account: core::result::Result<TableAccount, EngineError>| -> Result<SpanAccount> {
        let account = account.map_err(refused)?;

        Ok(SpanAccount { key: resolved.account(account.index)?, role: account.role })
    };
    let instruction = |built: core::result::Result<BuiltInstruction<'_, C>, EngineError>| {
        let built = built.map_err(refused)?;
        let data = data(&built)?;
        let accounts = collect_sized(built.table_accounts().map_err(refused)?.map(account))?;

        Ok(SpanInstruction { program: resolved.account(built.program_index)?, accounts, data: Cow::Owned(data) })
    };

    let count = recipe.implementation().instructions().map_err(refused)?.len();

    collect_with_capacity(count, recipe.instructions(chain).map_err(refused)?.map(instruction))
}

/// The data of most instructions fits, so it is allocated once. Its exact length would cost a
/// second pass over the segments.
const USUAL_DATA_LEN: usize = 64;

/// The bytes of the instruction's data segments, one after another.
pub fn data<C: Chain>(built: &BuiltInstruction<'_, C>) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(USUAL_DATA_LEN);
    built
        .data()
        .try_for_each(|segment| segment.map(|segment| data.extend_from_slice(segment.as_slice())))
        .map_err(refused)?;

    Ok(data)
}

#[cfg(test)]
mod tests {
    use intents_compiler::Catalog;
    use intents_engine::{NoAccounts, Payers};
    use intents_spec::Address as SpecAddress;

    use super::*;
    use crate::error::RegistryError;

    const FIRST: SpecAddress = SpecAddress([3; 32]);
    const SECOND: SpecAddress = SpecAddress([4; 32]);
    const OTHER: SpecAddress = SpecAddress([9; 32]);
    const PAYER: SpecAddress = SpecAddress([1; 32]);

    /// Compiled documents of an interface with `outputs`, and of a static recipe that binds the
    /// outputs that `bound` names to its accounts.
    struct Compiled {
        interface: Vec<u8>,
        implementation: Vec<u8>,
        intent: Vec<u8>,
    }

    impl Compiled {
        fn new(outputs: &str, bound: &str) -> Self {
            let mut catalog = catalog();
            let implementation = format!(
                r#"{{ "spec": "intents@1", "kind": "implementation", "id": "solana.org/test.outputs.static",
                     "version": "1.0.0", "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
                     "implements": "solana.org/test.outputs@^1",
                     "message": "name {{inputs.first}} and {{inputs.second}}",
                     "recipe": {{ "kind": "static",
                       "accounts": [{{ "name": "first", "address": "{{inputs.first}}" }},
                                    {{ "name": "second", "address": "{{inputs.second}}" }}],
                       "instructions": [{{ "program": "11111111111111111111111111111111", "accounts": ["first", "second"],
                                          "data": [{{ "value": "00", "encoding": "hex" }}] }}],
                       "outputs": {{ {bound} }} }} }}"#
            );
            let intent = format!(
                r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/test.outputs@^1",
                     "implementation": "solana.org/test.outputs.static@^1",
                     "inputs": {{ "first": "{}", "second": "{}" }} }}"#,
                Address::new_from_array(FIRST.0),
                Address::new_from_array(SECOND.0),
            );

            let interface = catalog.compile_interface(&interface(outputs)).unwrap().bytes.clone();
            let implementation = catalog.compile_implementation(&implementation).unwrap().bytes.clone();
            let intent = catalog.compile_intent(&intent).unwrap().bytes;

            Self { interface, implementation, intent }
        }

        /// The documents with an interface of the same id and version that declares `outputs`. The
        /// compiler refuses a static recipe that leaves an output unbound, so only a document that
        /// another tool wrote can reach the registry with one.
        fn under(self, outputs: &str) -> Self {
            let interface = catalog().compile_interface(&interface(outputs)).unwrap().bytes.clone();

            Self { interface, ..self }
        }

        /// Whether `stated` matches the outputs of the resolved recipe.
        fn matches(&self, stated: &[u8]) -> Result<bool> {
            let payers = Payers { fee: &PAYER, rent: &PAYER };
            let mut recipe = Recipe::parse(&self.interface, &self.implementation, &self.intent, payers).unwrap();
            recipe.resolve(&NoAccounts).unwrap();

            outputs_match(&recipe, stated)
        }
    }

    fn catalog() -> Catalog {
        Catalog::default().with_publisher("solana.org", SpecAddress([8; 32]))
    }

    fn interface(outputs: &str) -> String {
        format!(
            r#"{{ "spec": "intents@1", "kind": "interface", "id": "solana.org/test.outputs", "version": "1.0.0",
                 "inputs": [{{ "name": "first", "type": "address" }}, {{ "name": "second", "type": "address" }}],
                 "outputs": [{outputs}], "display": "Name {{inputs.first}} and {{inputs.second}}" }}"#
        )
    }

    const TWO_OUTPUTS: &str = r#"{ "name": "one", "type": "address" }, { "name": "two", "type": "address" }"#;
    const BOTH_BOUND: &str = r#""one": "first", "two": "second""#;

    fn stated(chunks: &[SpecAddress], tail: &[u8]) -> Vec<u8> {
        chunks.iter().flat_map(|address| address.0).chain(tail.iter().copied()).collect()
    }

    #[test]
    fn the_stated_outputs_match_only_each_bound_address_in_order() {
        let compiled = Compiled::new(TWO_OUTPUTS, BOTH_BOUND);

        assert!(compiled.matches(&stated(&[FIRST, SECOND], &[])).unwrap());
        assert!(!compiled.matches(&stated(&[SECOND, FIRST], &[])).unwrap());
        assert!(!compiled.matches(&stated(&[FIRST, OTHER], &[])).unwrap());
        assert!(!compiled.matches(&stated(&[OTHER, SECOND], &[])).unwrap());
    }

    #[test]
    fn fewer_or_more_chunks_or_a_partial_chunk_do_not_match() {
        let compiled = Compiled::new(TWO_OUTPUTS, BOTH_BOUND);

        assert!(!compiled.matches(&stated(&[FIRST], &[])).unwrap());
        assert!(!compiled.matches(&stated(&[], &[])).unwrap());
        assert!(!compiled.matches(&stated(&[FIRST, SECOND, OTHER], &[])).unwrap());
        assert!(!compiled.matches(&stated(&[FIRST, SECOND], &[0; 5])).unwrap());
        assert!(!compiled.matches(&stated(&[FIRST], &SECOND.0[..31])).unwrap());
    }

    #[test]
    fn a_recipe_of_no_outputs_matches_only_empty_outputs() {
        let compiled = Compiled::new("", "");

        assert!(compiled.matches(&[]).unwrap());
        assert!(!compiled.matches(&stated(&[FIRST], &[])).unwrap());
        assert!(!compiled.matches(&[0; 5]).unwrap());
    }

    /// Every address resolves before the result, so an output that the recipe cannot resolve fails
    /// even after an earlier output differs.
    #[test]
    fn a_refused_address_fails_after_a_mismatch() {
        let optional = r#"{ "name": "one", "type": "address" }, { "name": "two", "type": "u64", "optional": true }"#;
        let compiled = Compiled::new(r#"{ "name": "one", "type": "address" }"#, r#""one": "first""#).under(optional);

        let refused = |stated: &[u8]| compiled.matches(stated).err() == Some(RegistryError::RecipeRefused.into());

        assert!(refused(&stated(&[OTHER, SECOND], &[])));
        assert!(refused(&stated(&[FIRST, SECOND], &[])));
    }
}
