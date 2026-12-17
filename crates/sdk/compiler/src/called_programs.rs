//! The builds whose programs nothing fixes. The registry refuses a built instruction whose program
//! is not in the implementation's address table (`EXECUTOR_DESIGN.md` 2.2, rule 3).
//!
//! A static or shielded recipe lists its instructions, so each program must be a static account. A
//! builder or an endpoint chooses its instructions, so an `invokesOnly` postcondition must bound
//! their programs. The address table holds every static account and every `invokesOnly` program.

use intents_spec::wire::Accounts;
use intents_spec::{AddressSource, Implementation, RecipeKind, SpecError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnnamedCall {
    /// A listed instruction whose program account has no static address.
    UnfixedProgram { instruction: usize },
    /// A builder or an endpoint with no `invokesOnly`. Only a read may have none, because it builds
    /// no instructions.
    Unbounded,
}

/// Each call of the implementation's build that its address table cannot name, in instruction order.
pub fn unnamed_calls(implementation: &Implementation<'_>) -> Result<Vec<UnnamedCall>, SpecError> {
    match implementation.recipe()? {
        RecipeKind::Static | RecipeKind::Shielded => implementation
            .instructions()?
            .iter()
            .enumerate()
            .map(|(at, instruction)| {
                let source = implementation.entry::<Accounts>(instruction.program)?.address()?;

                Ok((!is_static(source)).then_some(UnnamedCall::UnfixedProgram { instruction: at }))
            })
            .filter_map(Result::transpose)
            .collect(),
        RecipeKind::Program | RecipeKind::Remote | RecipeKind::RemoteTransaction => {
            match states_invokes_only(implementation)? {
                true => Ok(Vec::new()),
                false => Ok(vec![UnnamedCall::Unbounded]),
            }
        }
        RecipeKind::Read | RecipeKind::RemoteOutputs => Ok(Vec::new()),
    }
}

fn states_invokes_only(implementation: &Implementation<'_>) -> Result<bool, SpecError> {
    for condition in implementation.implementation_post_conditions()? {
        if condition.decode()?.invokes_only().is_some() {
            return Ok(true);
        }
    }

    Ok(false)
}

fn is_static(source: AddressSource) -> bool {
    match source {
        AddressSource::Static { .. } => true,
        AddressSource::Value { .. }
        | AddressSource::Pda { .. }
        | AddressSource::Ata { .. }
        | AddressSource::AccountBytes { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{edit, full_catalog, TOKEN_2022_TRANSFER};
    use intents_spec::{Index, InstructionV1};

    const INVOKES_ONLY: &str = r#",
    { "invokesOnly": [
        "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
        "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
        "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"
      ] }"#;

    fn calls(bytes: &[u8]) -> Vec<UnnamedCall> {
        unnamed_calls(&Implementation::parse(bytes).unwrap()).unwrap()
    }

    #[test]
    fn a_static_recipe_names_each_program_that_it_lists() {
        let catalog = full_catalog();
        let compiled = catalog.implementations().find(|compiled| compiled.id.name == "splToken.transfer").unwrap();

        assert_eq!(calls(&compiled.bytes), []);
    }

    #[test]
    fn a_builder_names_each_program_of_its_invokes_only() {
        let catalog = full_catalog();
        let compiled = catalog.implementations().find(|compiled| compiled.id.name == "token2022.transfer").unwrap();

        assert_eq!(calls(&compiled.bytes), []);
    }

    #[test]
    fn a_builder_with_no_invokes_only_is_unbounded() {
        let mut catalog = full_catalog();
        let text = edit(TOKEN_2022_TRANSFER, INVOKES_ONLY, "");
        let text = edit(&text, r#""1.1.2""#, r#""1.1.3""#);
        let compiled = catalog.compile_implementation(&text).unwrap();

        assert_eq!(calls(&compiled.bytes), [UnnamedCall::Unbounded]);
    }

    #[test]
    fn a_program_account_with_no_static_address_is_unfixed() {
        let catalog = full_catalog();
        let compiled = catalog.implementations().find(|compiled| compiled.id.name == "splToken.transfer").unwrap();
        let mut bytes = compiled.bytes.clone();
        retarget_token_instruction(&mut bytes);

        assert_eq!(calls(&bytes), [UnnamedCall::UnfixedProgram { instruction: 1 }]);
    }

    /// Points the Token instruction at the `to` account, whose address is an input. The compiler
    /// never writes this, so the test edits the bytes.
    fn retarget_token_instruction(bytes: &mut [u8]) {
        let view = Implementation::parse(bytes).unwrap();
        let to = view.accounts().unwrap().iter().position(|account| view.text(account.name).unwrap() == b"to");
        let instructions = view.instructions().unwrap();
        let token = &instructions[1];
        let at = std::ptr::from_ref(token).addr().checked_sub(bytes.as_ptr().addr()).unwrap();
        let retargeted = InstructionV1 { program: Index::new(u8::try_from(to.unwrap()).unwrap()), ..*token };

        let size = core::mem::size_of::<InstructionV1>();
        bytes[at..at.saturating_add(size)].copy_from_slice(bytemuck::bytes_of(&retargeted));
    }
}
