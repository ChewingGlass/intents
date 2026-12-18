//! A static recipe: the engine builds the instructions, and each one must equal the span's
//! instruction at its place: the program, each account, and the data, byte for byte. At the top
//! level each account's role must be its role in the transaction, as [`super::roles`] checks it.
//! Elsewhere each role must be one that the built role admits ([`intents_spec::AccountRole::admits`]):
//! an address that signs the intent may add the signer role, and no entry drops one.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Chain, Recipe};
use intents_guards::Meta;

use crate::error::RegistryError;
use crate::verify::refused;
use crate::verify::span::{SpanInstruction, SpanKind};

/// The number of instructions that the recipe builds.
pub fn count(recipe: &Recipe<'_>) -> Result<usize> {
    Ok(recipe.implementation().instructions().map_err(|error| refused(error.into()))?.len())
}

/// The output addresses that the implementation binds, in borsh.
pub fn outputs(recipe: &Recipe<'_>) -> Result<Vec<u8>> {
    let count = recipe.interface().outputs().map_err(|error| refused(error.into()))?.len();

    (0u8..)
        .take(count)
        .map(intents_spec::Index::new)
        .map(|output| recipe.output_address(output).map(|address| address.0).map_err(refused))
        .collect::<Result<Vec<_>>>()
        .map(|addresses| addresses.concat())
}

/// The implementation's instructions, each account with its built role.
pub fn build<C: Chain>(recipe: &Recipe<'_>, chain: &C) -> Result<Vec<SpanInstruction<'static>>> {
    recipe
        .instructions(chain)
        .map_err(refused)?
        .map(|built| {
            let built = built.map_err(refused)?;
            let account = |account: core::result::Result<_, _>| -> Result<Meta> {
                let account: intents_engine::BuiltAccount<'_> = account.map_err(refused)?;

                Ok(Meta { address: *account.address, role: account.role })
            };
            let data = built.data().try_fold(Vec::new(), |mut data, segment| {
                data.extend_from_slice(segment.map_err(refused)?.as_slice());

                Ok::<Vec<u8>, anchor_lang::Error>(data)
            })?;

            Ok(SpanInstruction {
                program: *built.program,
                accounts: built.accounts().map(account).collect::<Result<_>>()?,
                data: Cow::Owned(data),
            })
        })
        .collect()
}

/// Builds the implementation's instructions once, and compares each with the span's instruction at
/// its place. Returns each account of the built instructions with its built role, in order.
pub fn compare<C: Chain>(
    recipe: &Recipe<'_>,
    chain: &C,
    span: &[SpanInstruction<'_>],
    kind: SpanKind<'_>,
) -> Result<Vec<Meta>> {
    require!(count(recipe)? == span.len(), RegistryError::WrongSegmentLayout);

    let compares_roles = kind.compares_roles();
    let mut named = Vec::new();

    recipe.instructions(chain).map_err(refused)?.zip(span).try_for_each(|(expected, actual)| {
        let expected = expected.map_err(refused)?;
        require!(actual.program == *expected.program, RegistryError::WrongInstruction);
        require!(actual.accounts.len() == expected.accounts_len(), RegistryError::WrongInstruction);

        expected.accounts().zip(&actual.accounts).try_for_each(|(account, meta)| {
            let account = account.map_err(refused)?;
            require!(meta.address == *account.address, RegistryError::WrongInstruction);
            let role_matches = !compares_roles
                || meta.role == account.role
                || account.role.admits(meta.role, recipe.signs_intent(account.address).map_err(refused)?);

            require!(role_matches, RegistryError::WrongInstruction);

            named.push(Meta { address: *account.address, role: account.role });

            Ok::<(), anchor_lang::Error>(())
        })?;

        let end = expected.data().try_fold(0usize, |offset, segment| {
            let segment = segment.map_err(refused)?;
            let bytes = segment.as_slice();
            let end = offset.checked_add(bytes.len()).ok_or(ProgramError::ArithmeticOverflow)?;
            require!(actual.data.get(offset..end) == Some(bytes), RegistryError::WrongInstruction);

            Ok::<usize, anchor_lang::Error>(end)
        })?;
        require!(end == actual.data.len(), RegistryError::WrongInstruction);

        Ok::<(), anchor_lang::Error>(())
    })?;

    Ok(named)
}

#[cfg(test)]
mod tests {
    use intents_compiler::Catalog;
    use intents_engine::{NoAccounts, Payers, Resolution};
    use intents_spec::{AccountRole, Address as SpecAddress};

    use super::*;

    const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass");
    const INTERFACE: &str = include_str!("../../../../../definitions/chewing.glass/interfaces/token/transfer.json");
    const IMPLEMENTATION: &str =
        include_str!("../../../../../definitions/chewing.glass/implementations/system/token/transfer.json");
    const INTENT: &str = include_str!("../../../../../fixtures/intents/system-transfer.json");
    const AMOUNT: u64 = 250_000_000;

    struct Compiled {
        interface: Vec<u8>,
        implementation: Vec<u8>,
        intent: Vec<u8>,
        payer: SpecAddress,
    }

    fn compiled() -> Compiled {
        let interfaces = std::path::PathBuf::from(DEFINITIONS).join("interfaces");
        let mut catalog = Catalog::default()
            .with_publisher("chewing.glass", SpecAddress([7; 32]))
            .compile_read_interfaces(&interfaces);

        Compiled {
            interface: catalog.compile_interface(INTERFACE).unwrap().bytes.clone(),
            implementation: catalog.compile_implementation(IMPLEMENTATION).unwrap().bytes.clone(),
            intent: catalog.compile_intent(INTENT).unwrap().bytes,
            payer: SpecAddress([9; 32]),
        }
    }

    fn address(text: &str) -> SpecAddress {
        SpecAddress(text.parse::<Address>().unwrap().to_bytes())
    }

    /// The recipe's System transfer with the roles `from` and `to`.
    fn transfer(from: AccountRole, to: AccountRole) -> [SpanInstruction<'static>; 1] {
        let accounts = alloc::vec![
            Meta { address: address("7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU"), role: from },
            Meta { address: address("9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM"), role: to },
        ];
        let data = [&2u32.to_le_bytes()[..], &AMOUNT.to_le_bytes()].concat();

        [SpanInstruction { program: SpecAddress([0; 32]), accounts, data: Cow::Owned(data) }]
    }

    /// `from` is a signer input that the recipe builds as a signer. An inner span may not drop that
    /// role, and may not add the signer role to `to`, which signs nothing.
    #[test]
    fn an_inner_span_may_add_the_signer_role_only_and_never_drop_it() {
        let compiled = compiled();
        let payers = Payers { fee: &compiled.payer, rent: &compiled.payer };
        let mut recipe =
            Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers).unwrap();
        assert!(matches!(recipe.resolve(&NoAccounts), Ok(Resolution::Complete)));
        let compares = |span: &[SpanInstruction<'_>]| compare(&recipe, &NoAccounts, span, SpanKind::Inner).is_ok();

        assert!(compares(&transfer(AccountRole::WritableSigner, AccountRole::Writable)));
        assert!(!compares(&transfer(AccountRole::Writable, AccountRole::Writable)));
        assert!(!compares(&transfer(AccountRole::WritableSigner, AccountRole::WritableSigner)));
    }
}
