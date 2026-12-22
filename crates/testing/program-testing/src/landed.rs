use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::Keypair;

use intents_message::solana_address;
use intents_planner::{LandedTransaction, Plan, TokenBalance};
use intents_spec::chain::token::{TokenAccount, TokenIdentity};
use intents_spec::Address;

use crate::sending::{send, SendError};

/// Sends the plan, and reads the token balances of its accounts before and after. They are the ones
/// that RPC's `getTransaction` shows, and LiteSVM records none.
pub fn send_landed(svm: &mut LiteSVM, plan: &Plan, signers: &[&Keypair]) -> Result<LandedTransaction, SendError> {
    let accounts = plan.transaction.accounts();

    let before = holdings(svm, &accounts);
    send(svm, plan, signers)?;
    let after = holdings(svm, &accounts);

    let balances = before.into_iter().zip(after).filter_map(|(before, after)| {
        let TokenIdentity { mint, authority: owner, .. } = before.or(after)?.identity;
        let amount = |holding: Option<Holding>| holding.map_or(0, |holding| holding.amount);

        Some(TokenBalance { owner, mint, before: amount(before), after: amount(after) })
    });

    Ok(LandedTransaction { balances: balances.collect(), ..LandedTransaction::default() })
}

#[derive(Clone, Copy)]
struct Holding {
    identity: TokenIdentity,
    amount: u64,
}

fn holdings(svm: &LiteSVM, accounts: &[Address]) -> Vec<Option<Holding>> {
    let read = |account: &Address| {
        let account = svm.get_account(&solana_address(*account))?;
        let token = TokenAccount::parse(&Address(account.owner.to_bytes()), &account.data)?;

        Some(Holding { identity: token.identity()?, amount: token.balance()? })
    };

    accounts.iter().map(read).collect()
}
