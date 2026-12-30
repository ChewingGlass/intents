//! The guards of one segment, from its recipe, its outputs, and the guarded accounts before the
//! span.

use alloc::vec::Vec;

use intents_engine::{Condition, EngineError, PresentSigner, Recipe, SignerKind};
use intents_spec::Address;

use crate::coverage::RemoteBuild;
use crate::guards::{GuardInputs, GuardedAccount, Scope};
use crate::snapshot::Snapshot;
use crate::GuardError;

/// What the guards of one segment read.
pub struct Guard<'g, 'a> {
    pub recipe: &'g Recipe<'a>,
    /// The interface's outputs, in borsh.
    pub outputs: &'g [u8],
    /// The guarded accounts before the span.
    pub accounts: &'g [GuardedAccount<'g>],
    /// The most that the rent payer spends on new accounts in the segment.
    pub rent_cap: u64,
    /// The accounts that sign in the span, from [`crate::span_signers`].
    pub signers: &'g [Address],
    /// The signer inputs that the intent holds, from [`Recipe::present_signers`].
    pub signer_inputs: &'g [PresentSigner],
}

impl<'g> Guard<'g, '_> {
    /// The snapshot of the guards with the values that they compare against.
    pub fn snapshot(&self) -> Result<Snapshot, GuardError> {
        let resolved = self.recipe.onchain_conditions(self.outputs)?;

        self.inputs(collect_bounded(resolved, PAYERS)?)?.snapshot(Scope::Every)
    }

    /// Fails unless every guard holds from `self.accounts` to `after`, the same accounts after the
    /// span. It evaluates the snapshot as `execute` does.
    #[cfg(not(target_os = "solana"))]
    pub fn holds(&self, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        self.snapshot()?.holds(after)
    }

    /// Fails unless the guards of rule 3 hold from `self.accounts` to `after`: the authorities of
    /// each native kind, the supply of each mint of a kept key, and the accounts that held nothing.
    /// The planner checks a simulation with it, as `execute` checks the chain, because its
    /// own check of the amounts reads the fee that the simulation charged.
    #[cfg(not(target_os = "solana"))]
    pub fn authorities_hold(&self, after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let conditions = self.recipe.conditions(self.outputs)?.collect::<Result<Vec<_>, _>>()?;

        self.inputs(conditions)?.snapshot(Scope::Authorities)?.holds(after)
    }

    fn inputs(&self, conditions: Vec<Condition<'g>>) -> Result<GuardInputs<'g>, GuardError> {
        let remote = RemoteBuild::of(self.recipe.implementation().recipe().map_err(EngineError::from)?);
        let inputs = self.signer_inputs;
        let mut owners = Vec::with_capacity(inputs.len().saturating_add(PAYERS));
        owners.extend(inputs.iter().map(|input| input.address));

        Ok(GuardInputs {
            conditions,
            owners,
            remote,
            accounts: self.accounts,
            recipe: Some(self.recipe),
            payers: self.recipe.payers(),
            rent_cap: self.rent_cap,
            signers: self.signers,
            created: inputs
                .iter()
                .filter(|input| input.kind == SignerKind::NewAccount)
                .map(|input| input.address)
                .collect(),
            kinds: collect_bounded(self.recipe.account_kinds()?, 0)?,
        }
        .measure_payers())
    }
}

/// The fee payer and the rent payer, which [`GuardInputs::measure_payers`] may add to the owners and
/// the conditions.
const PAYERS: usize = 2;

/// `items` in a list with room for the most that the iterator states and `more`. A collect into a
/// `Result` loses that bound, so its list grows.
fn collect_bounded<T, E>(mut items: impl Iterator<Item = Result<T, E>>, more: usize) -> Result<Vec<T>, E> {
    let (least, most) = items.size_hint();
    let mut collected = Vec::with_capacity(most.unwrap_or(least).saturating_add(more));
    items.try_for_each(|item| item.map(|item| collected.push(item)))?;

    Ok(collected)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use intents_compiler::Catalog;
    use intents_engine::Payers;

    use super::*;
    use crate::guards::leaked;
    use crate::GuardError;

    const FROM: [u8; 32] = [1; 32];
    const PAYER: [u8; 32] = [2; 32];
    const MINT: [u8; 32] = [3; 32];
    const TO: [u8; 32] = [6; 32];
    const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

    struct Documents {
        interface: Vec<u8>,
        implementation: Vec<u8>,
        intent: Vec<u8>,
    }

    fn signer_inputs(recipe: &Recipe<'_>) -> Vec<PresentSigner> {
        recipe.present_signers().unwrap().collect::<Result<_, _>>().unwrap()
    }

    fn base58(bytes: [u8; 32]) -> alloc::string::String {
        bs58::encode(bytes).into_string()
    }

    fn spl_transfer() -> Documents {
        declared_transfer("")
    }

    /// The SPL Token transfer, with `declarations` before its postconditions.
    fn declared_transfer(declarations: &str) -> Documents {
        let mut catalog = Catalog::default()
            .with_publisher("solana.org", Address([7; 32]))
            .with_publisher("chewing.glass", Address([9; 32]))
            .compile_every_read_interface(std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../definitions"
            )));
        let interface = catalog
            .compile_interface(include_str!(
                "../../../../definitions/solana.org/compiled/interfaces/token/transfer.json"
            ))
            .unwrap()
            .bytes
            .clone();
        let source = include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json");
        let source = match declarations.is_empty() {
            true => std::borrow::ToOwned::to_owned(source),
            false => {
                source.replace("\n  \"postConditions\": [", &std::format!("\n{declarations},\n  \"postConditions\": ["))
            }
        };
        let implementation = catalog.compile_implementation(&source).unwrap().bytes.clone();
        let intent = include_str!("../../../../fixtures/intents/spl-token-transfer.json")
            .replace("7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU", &base58(FROM))
            .replace("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", &base58(MINT))
            .replace("9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM", &base58(TO));

        Documents { interface, implementation, intent: catalog.compile_intent(&intent).unwrap().bytes }
    }

    fn token_account(authority: [u8; 32], amount: u64) -> Vec<u8> {
        [&MINT[..], &authority, &amount.to_le_bytes(), &[0; 165 - 72]].concat()
    }

    fn token_program() -> Address {
        Address(solana_address::Address::from_str_const(TOKEN_PROGRAM).to_bytes())
    }

    const RENT_CAP: u64 = 2_039_280;

    /// The guards of the transfer that the intent states, from `before` to `after`, when
    /// `rent_payer` pays the rent.
    fn holds_paid(
        before: &[GuardedAccount<'_>],
        after: &[GuardedAccount<'_>],
        rent_payer: &Address,
    ) -> Result<(), GuardError> {
        let documents = spl_transfer();
        let payers = Payers { fee: &Address(PAYER), rent: rent_payer };
        let recipe = Recipe::parse(&documents.interface, &documents.implementation, &documents.intent, payers).unwrap();
        let signers = [Address(PAYER), Address(FROM)];

        Guard {
            recipe: &recipe,
            outputs: &[],
            accounts: before,
            rent_cap: RENT_CAP,
            signers: &signers,
            signer_inputs: &signer_inputs(&recipe),
        }
        .holds(after)
    }

    fn token(address: [u8; 32], data: &[u8]) -> GuardedAccount<'_> {
        GuardedAccount { address: leaked(Address(address)), owner: leaked(token_program()), lamports: 1, data }
    }

    fn system(address: [u8; 32], lamports: u64) -> GuardedAccount<'static> {
        GuardedAccount { address: leaked(Address(address)), owner: leaked(Address::default()), lamports, data: &[] }
    }

    /// The payer pays the rent, so its lamports may fall by the rent cap and no more.
    #[test]
    fn the_payer_spends_at_most_the_rent_cap() {
        let (source, source_after) = (token_account(FROM, 300_000_000), token_account(FROM, 200_000_000));
        let (destination, destination_after) = (token_account(TO, 7), token_account(TO, 100_000_007));
        let before = [token([4; 32], &source), token([8; 32], &destination), system(PAYER, 3 * RENT_CAP)];
        let after = |payer| [token([4; 32], &source_after), token([8; 32], &destination_after), system(PAYER, payer)];

        assert_eq!(holds_paid(&before, &after(2 * RENT_CAP), &Address(PAYER)), Ok(()));
        assert_eq!(holds_paid(&before, &after(2 * RENT_CAP - 1), &Address(PAYER)), Err(GuardError::Violated));
    }

    /// The sender pays the rent, so its lamports may fall by the rent cap, and the fee payer's by
    /// nothing.
    #[test]
    fn a_sender_that_pays_the_rent_may_spend_the_rent_cap() {
        let (source, source_after) = (token_account(FROM, 300_000_000), token_account(FROM, 200_000_000));
        let (destination, destination_after) = (token_account(TO, 7), token_account(TO, 100_000_007));
        let before = [system(FROM, 3 * RENT_CAP), token([4; 32], &source), token([8; 32], &destination)];
        let after = |from| [system(FROM, from), token([4; 32], &source_after), token([8; 32], &destination_after)];

        assert_eq!(holds_paid(&before, &after(2 * RENT_CAP), &Address(FROM)), Ok(()));
        assert_eq!(holds_paid(&before, &after(2 * RENT_CAP - 1), &Address(FROM)), Err(GuardError::Violated));
    }

    #[test]
    fn refuses_an_outflow_from_two_token_accounts() {
        let first = token_account(FROM, 500);
        let second = token_account(FROM, 7);
        let accounts = [token([4; 32], &first), token([5; 32], &second)];

        assert_eq!(holds_paid(&accounts, &accounts, &Address(PAYER)), Err(GuardError::SeveralAccounts));
    }

    fn holds(before: &[GuardedAccount<'_>], after: &[GuardedAccount<'_>]) -> Result<(), GuardError> {
        let documents = spl_transfer();
        let payers = Payers { fee: &Address(PAYER), rent: &Address(PAYER) };
        let recipe = Recipe::parse(&documents.interface, &documents.implementation, &documents.intent, payers).unwrap();
        let signers = [Address(PAYER)];

        Guard {
            recipe: &recipe,
            outputs: &[],
            accounts: before,
            rent_cap: RENT_CAP,
            signers: &signers,
            signer_inputs: &signer_inputs(&recipe),
        }
        .holds(after)
    }

    /// A static recipe has no remote build, so its guards add no coverage. A span that writes an
    /// account of an unknown kind gets the same checks as a span that does not write it.
    #[test]
    fn a_static_recipe_writes_an_unknown_account_with_no_coverage() {
        let documents = spl_transfer();
        let payers = Payers { fee: &Address(PAYER), rent: &Address(PAYER) };
        let recipe = Recipe::parse(&documents.interface, &documents.implementation, &documents.intent, payers).unwrap();
        let (source, source_after) = (token_account(FROM, 300_000_000), token_account(FROM, 200_000_000));
        let (destination, destination_after) = (token_account(TO, 7), token_account(TO, 100_000_007));
        let pool = GuardedAccount { address: &Address([9; 32]), owner: &Address([12; 32]), lamports: 1, data: &[5] };
        let before = [token([4; 32], &source), token([8; 32], &destination), system(PAYER, 10), pool];
        let signers = [Address(PAYER)];
        let present = signer_inputs(&recipe);
        let guard = Guard {
            recipe: &recipe,
            outputs: &[],
            accounts: &before,
            rent_cap: RENT_CAP,
            signers: &signers,
            signer_inputs: &present,
        };
        let conditions = recipe.onchain_conditions(&[]).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
        let inputs = guard.inputs(conditions).unwrap();
        let without_pool = Guard { accounts: &before[..3], ..guard };

        assert!(inputs.remote.is_none());
        assert!(guard.snapshot().unwrap().same_checks(&without_pool.snapshot().unwrap()));

        let changed = GuardedAccount { lamports: 2, data: &[6], ..pool };
        let after = [token([4; 32], &source_after), token([8; 32], &destination_after), system(PAYER, 10), changed];

        assert_eq!(guard.holds(&after), Ok(()));
    }

    /// The payer signs, so the span can neither assign it to another program nor allocate it (F3).
    #[test]
    fn a_signer_keeps_its_owner_and_its_data_length() {
        let source = token_account(FROM, 300_000_000);
        let source_after = token_account(FROM, 200_000_000);
        let destination = token_account(TO, 7);
        let destination_after = token_account(TO, 100_000_007);
        let token = |address: [u8; 32], data| GuardedAccount {
            address: leaked(Address(address)),
            owner: leaked(token_program()),
            lamports: 1,
            data,
        };
        let payer = |owner: Address, data| GuardedAccount {
            address: &Address(PAYER),
            owner: leaked(owner),
            lamports: 10,
            data,
        };
        let before = [token([4; 32], &source), token([8; 32], &destination), payer(Address::default(), &[])];
        let after = |payer_after| [token([4; 32], &source_after), token([8; 32], &destination_after), payer_after];

        assert_eq!(holds(&before, &after(payer(Address::default(), &[]))), Ok(()));
        assert_eq!(holds(&before, &after(payer(Address([5; 32]), &[]))), Err(GuardError::Violated));
        assert_eq!(holds(&before, &after(payer(Address::default(), &[0; 8]))), Err(GuardError::Violated));
    }

    /// The sender is a signer input, so rule 3 keeps the authority of the mint that it controls,
    /// while the supply may change (F3).
    #[test]
    fn a_signers_mint_authority_does_not_change() {
        let source = token_account(FROM, 300_000_000);
        let source_after = token_account(FROM, 200_000_000);
        let destination = token_account(TO, 7);
        let destination_after = token_account(TO, 100_000_007);
        let mint = |authority: [u8; 32], supply: u64| {
            [&[1u8, 0, 0, 0][..], &authority, &supply.to_le_bytes(), &[6, 1], &[0; 36]].concat()
        };
        let (held, minted, taken) = (mint(FROM, 5), mint(FROM, 9), mint([5; 32], 5));
        let token = |address: [u8; 32], data| GuardedAccount {
            address: leaked(Address(address)),
            owner: leaked(token_program()),
            lamports: 1,
            data,
        };
        let payer =
            GuardedAccount { address: &Address(PAYER), owner: leaked(Address::default()), lamports: 10, data: &[] };
        let before = [token([4; 32], &source), token([8; 32], &destination), token([3; 32], &held), payer];
        let after = |mint_after| {
            [token([4; 32], &source_after), token([8; 32], &destination_after), token([3; 32], mint_after), payer]
        };

        assert_eq!(holds(&before, &after(&minted)), Ok(()));
        assert_eq!(holds(&before, &after(&taken)), Err(GuardError::Violated));
    }

    /// A kind whose key at byte 1 is an authority, owned by `KIND_OWNER` and tagged `0xaa`.
    const KIND_OWNER: [u8; 32] = [11; 32];
    const VAULT: [u8; 32] = [12; 32];

    fn kind_declared() -> Documents {
        let kinds = std::format!(
            r#"  "accountKinds": [{{ "name": "test vault", "owner": "{}", "discriminator": "aa", "authorities": [{{ "offset": "1" }}] }}]"#,
            base58(KIND_OWNER)
        );

        declared_transfer(&kinds)
    }

    /// The vault names `authority` at byte 1.
    fn vault(authority: [u8; 32]) -> Vec<u8> {
        [&[0xaa][..], &authority, &[7; 8]].concat()
    }

    /// The guards of the transfer that the intent states, with `vault_before` and `vault_after`
    /// besides its token accounts.
    fn holds_declared(
        documents: &Documents,
        vault_before: &[GuardedAccount<'_>],
        vault_after: &[GuardedAccount<'_>],
    ) -> Result<(), GuardError> {
        let (source, source_after) = (token_account(FROM, 300_000_000), token_account(FROM, 200_000_000));
        let (destination, destination_after) = (token_account(TO, 7), token_account(TO, 100_000_007));
        let token = |address: [u8; 32], data| GuardedAccount {
            address: leaked(Address(address)),
            owner: leaked(token_program()),
            lamports: 1,
            data,
        };
        let before = [&[token([4; 32], &source), token([8; 32], &destination)][..], vault_before].concat();
        let after = [&[token([4; 32], &source_after), token([8; 32], &destination_after)][..], vault_after].concat();
        let payers = Payers { fee: &Address(PAYER), rent: &Address(PAYER) };
        let recipe = Recipe::parse(&documents.interface, &documents.implementation, &documents.intent, payers).unwrap();
        let signers = [Address(PAYER)];
        let present = signer_inputs(&recipe);
        let guard = Guard {
            recipe: &recipe,
            outputs: &[],
            accounts: &before,
            rent_cap: 0,
            signers: &signers,
            signer_inputs: &present,
        };

        guard.holds(&after)
    }

    /// A key of a declared kind that a signer input holds keeps its bytes, and a key that names
    /// another owner may change.
    #[test]
    fn a_declared_authority_of_a_signer_does_not_change() {
        let documents = kind_declared();
        let account =
            |address, owner, data| GuardedAccount { address: leaked(Address(address)), owner, lamports: 1, data };
        let (held, taken, other, other_taken) = (vault(FROM), vault(TO), vault([5; 32]), vault([6; 32]));
        let kind = Address(KIND_OWNER);

        assert_eq!(
            holds_declared(&documents, &[account(VAULT, &kind, &held)], &[account(VAULT, &kind, &held)]),
            Ok(())
        );
        assert_eq!(
            holds_declared(&documents, &[account(VAULT, &kind, &held)], &[account(VAULT, &kind, &taken)]),
            Err(GuardError::Violated)
        );
        assert_eq!(
            holds_declared(&documents, &[account(VAULT, &kind, &other)], &[account(VAULT, &kind, &other_taken)]),
            Ok(())
        );
        assert_eq!(
            holds_declared(&documents, &[account(VAULT, &Address([5; 32]), &held)], &[account(VAULT, &kind, &taken)]),
            Ok(()),
            "an account of another owner is not of the kind"
        );
    }

    fn transfer(source_after: u64, destination_after: u64, source_owner_after: [u8; 32]) -> Result<(), GuardError> {
        let source = token_account(FROM, 300_000_000);
        let destination = token_account(TO, 7);
        let source_after = [&MINT[..], &source_owner_after, &source_after.to_le_bytes(), &[0; 165 - 72]].concat();
        let destination_after = token_account(TO, destination_after);
        let account = |address: [u8; 32], data| GuardedAccount {
            address: leaked(Address(address)),
            owner: leaked(token_program()),
            lamports: 1,
            data,
        };
        let payer = |lamports| GuardedAccount {
            address: &Address(PAYER),
            owner: leaked(Address::default()),
            lamports,
            data: &[],
        };

        holds(
            &[account([4; 32], &source), account([8; 32], &destination), payer(10)],
            &[account([4; 32], &source_after), account([8; 32], &destination_after), payer(10)],
        )
    }

    #[test]
    fn the_guards_hold_for_the_transfer_that_the_intent_states() {
        assert_eq!(transfer(200_000_000, 100_000_007, FROM), Ok(()));
    }

    #[test]
    fn the_guards_refuse_a_larger_outflow_a_smaller_inflow_and_a_new_owner() {
        assert_eq!(transfer(199_999_999, 100_000_008, FROM), Err(GuardError::Violated));
        assert_eq!(transfer(200_000_000, 100_000_006, FROM), Err(GuardError::Violated));
        assert_eq!(transfer(200_000_000, 100_000_007, TO), Err(GuardError::Violated));
    }
}
