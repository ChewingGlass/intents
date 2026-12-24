//! The words of an implementation for a refusal of the engine. The engine names an `applies` check
//! or an account by its index, which only the implementation document resolves to text.

use intents_engine::EngineError;
use intents_render::printable;
use intents_spec::wire::{Accounts, AppliesChecks};
use intents_spec::{Applies, Implementation, Index};

use crate::PlanError;

/// `error` in the words of the implementation, or `error` itself when the document has no words
/// for it.
pub fn explained(error: PlanError, implementation: &[u8]) -> PlanError {
    let PlanError::Engine(engine) = error else { return error };
    let Ok(view) = Implementation::parse(implementation) else { return error };

    let stated = failed_check(&view, &engine).and_then(|applies| applies_message(&view, applies));

    let reason = stated.or_else(|| match engine {
        EngineError::WrongOwner { account } => account_name(&view, account)
            .map(|name| format!("its account `{name}` does not exist, or belongs to another program")),
        EngineError::AbsentAccount { account } => {
            account_name(&view, account).map(|name| format!("its account `{name}` does not exist"))
        }
        EngineError::ShortData { account } => {
            account_name(&view, account).map(|name| format!("its account `{name}` holds too little data"))
        }
        EngineError::AppliesFailed { .. }
        | EngineError::Spec(_)
        | EngineError::WrongDocument
        | EngineError::WrongInterface
        | EngineError::BadInput { .. }
        | EngineError::UnusedInput { .. }
        | EngineError::AddedInput { .. }
        | EngineError::WrongRecipe { .. }
        | EngineError::TooManyAccounts
        | EngineError::PrivateInput { .. }
        | EngineError::PayerAccount
        | EngineError::MissingData { .. }
        | EngineError::BadSeeds { .. }
        | EngineError::BadName
        | EngineError::BadStatedSigner
        | EngineError::LongBuilderStated
        | EngineError::ShortLandedAccounts
        | EngineError::NotResolved
        | EngineError::Unresolved { .. }
        | EngineError::UnboundOutput { .. }
        | EngineError::WrongOutput { .. }
        | EngineError::BadEncoding
        | EngineError::BadCondition
        | EngineError::ReadRecipe
        | EngineError::LandedOverflow
        | EngineError::Compute
        | EngineError::EnsureFailed { .. } => None,
    });
    let name = view.name().ok().and_then(|name| printable(name).ok());

    match (name, reason) {
        (Some(name), Some(reason)) => PlanError::DoesNotApply { implementation: name.to_owned(), reason },
        (None, _) | (_, None) => error,
    }
}

/// The `applies` check that `error` breaks. An address that reads an account of another owner fails
/// before the checks run, so the error then breaks the owner check of that account.
pub fn failed_check(view: &Implementation<'_>, error: &EngineError) -> Option<Index<AppliesChecks>> {
    if let EngineError::AppliesFailed { applies } = error {
        return Some(*applies);
    }

    let (EngineError::WrongOwner { account } | EngineError::AbsentAccount { account }) = error else { return None };
    let position = view.applies_checks().ok()?.iter().position(
        |check| matches!(check.applies(), Ok(Applies::Owner { value, .. }) if value.account() == Some(*account)),
    )?;

    u8::try_from(position).ok().map(Index::new)
}

fn applies_message(view: &Implementation<'_>, applies: Index<AppliesChecks>) -> Option<String> {
    let message = view.applies_message(applies).ok()??;

    printable(message).ok().map(str::to_owned)
}

fn account_name(view: &Implementation<'_>, account: Index<Accounts>) -> Option<String> {
    let entry = view.accounts().ok()?.get(usize::from(account))?;

    printable(view.text(entry.name).ok()?).ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use intents_spec::chain::token::TOKEN_PROGRAM;
    use intents_spec::Address;

    use crate::planner::{Planner, Step};
    use crate::test_support::{account, chain, request, Compiled, SCRATCH};
    use crate::Account;

    macro_rules! definition {
        ($path:literal) => {
            include_str!(concat!("../../../../definitions/chewing.glass/", $path))
        };
    }

    const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const NATIVE: &str = "11111111111111111111111111111111";

    /// The text of the planner's refusal on a chain that holds the mint and no token account.
    fn refusal(documents: &Compiled) -> String {
        let mut accounts = chain();
        let mint = Account { owner: TOKEN_PROGRAM, lamports: 1, data: [&[0; 44][..], &[6, 1], &[0; 36]].concat() };
        let answer = |address: &Address| (*address == account(USDC)).then(|| mint.clone());
        let mut planner = match Planner::new(&request(&[documents], 5_000), SCRATCH) {
            Ok(planner) => planner,
            Err(error) => return error.to_string(),
        };

        match planner.next(&accounts) {
            Ok(Step::Fetch(addresses)) => {
                accounts.insert_fetched(&addresses, addresses.iter().map(answer).collect::<Vec<Option<Account>>>());
            }
            Err(error) => return error.to_string(),
            Ok(_) => panic!("the planner does not fetch"),
        }

        planner.next(&accounts).err().as_ref().map(ToString::to_string).unwrap()
    }

    fn close(mint: &str) -> Compiled {
        let intent = format!(
            r#"{{
                "spec": "intents@1",
                "kind": "intent",
                "interface": "chewing.glass/token.close@^1",
                "implementation": "chewing.glass/splToken.close@^1",
                "inputs": {{ "owner": "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU", "mint": "{mint}" }}
            }}"#
        );

        Compiled::compile_with_interface(
            definition!("interfaces/token/close.json"),
            definition!("implementations/splToken/close.json"),
            &intent,
        )
    }

    #[test]
    fn an_absent_token_account_gives_the_words_of_its_check() {
        assert_eq!(
            refusal(&close(USDC)),
            "splToken.close refused the request: the owner has no account of this token to close."
        );
    }

    #[test]
    fn a_failed_check_of_an_input_gives_its_words() {
        assert_eq!(refusal(&close(NATIVE)), "splToken.close refused the request: SOL has no token account to close.");
    }
}
