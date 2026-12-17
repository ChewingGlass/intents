//! One span of an intent, which `Verify` and `BeginFlowStep` both check: the facts of its accounts,
//! the registry documents that it names, and the registry call that checks it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_inner_intent::{FreshAccount, InnerIntent, Pda, RentPolicy, SignedTextPolicy};
use intents_vector_text::accounts::PassedAccount;
use intents_vector_text::compact::{version_document, Documents};
use intents_vector_text::operation::{Operation, SpanRequest};
use intents_vector_text::shape::Shape;
use intents_vector_text::vector::VectorHeader;
use intents_vector_text::wallet::Wallet;
use intents_vector_text::{VectorTextError, REGISTRY};

use crate::scope::ScopeAccounts;
use crate::VerifierProgram;

/// The accounts of `begin_inner_intent` that hold the interface and implementation versions.
const INTERFACE_VERSION: usize = 4;
const IMPLEMENTATION_VERSION: usize = 5;

/// Checks the span of `shape` against `invocation`, whose accounts are `accounts`.
pub fn check_operation(
    shape: &Shape<'_>,
    wallet: &Wallet,
    invocation: &[u8],
    accounts: &[AccountView],
    allow_relay: bool,
) -> Result<Operation> {
    let passed: Vec<PassedAccount> = accounts.iter().map(passed_account).collect();
    let interface = registry_data(accounts, INTERFACE_VERSION)?;
    let implementation = registry_data(accounts, IMPLEMENTATION_VERSION)?;
    let documents = Documents {
        interface: version_document(&interface, b"account:InterfaceV1")?,
        implementation: version_document(&implementation, b"account:ImplementationV1")?,
    };

    let request = SpanRequest { invocation, accounts: &passed, documents, allow_relay };
    let operation = Operation::check(shape, wallet, request)?;

    if operation.closes_vector {
        require_unmigrated(wallet, accounts)?;
    }

    Ok(operation)
}

/// Refuses a `Close` of a Vector account that `Migrate` moved. Vector lets the first key create
/// the address again, and with it the system wallet and all that it holds or controls. The seed
/// commits to the whole stored key, scope tail included, so a `Migrate` that changes only the scope
/// also makes every later `Close` fail. `Withdraw` still moves the lamports out.
fn require_unmigrated(wallet: &Wallet, accounts: &[AccountView]) -> Result<()> {
    let vector =
        accounts.iter().find(|view| view.address() == wallet.address()).ok_or(ProgramError::NotEnoughAccountKeys)?;
    require!(!VectorHeader::is_migrated(&vector.try_borrow()?)?, VectorTextError::MigratedClose);

    Ok(())
}

/// The intent that the system wallet runs, once `end_intent` is checked to list what it guards.
pub fn inner_intent<'a, P: VerifierProgram>(
    operation: &'a Operation,
    accounts: &'a [AccountView],
    wallet: &Wallet,
    shape: &Shape<'_>,
    scope: &ScopeAccounts<'_>,
) -> Result<InnerIntent<'a>> {
    let pda = Pda::new(*wallet.system(), &P::VECTOR_PROGRAM);
    let intent =
        InnerIntent::as_pda(accounts, &operation.check, pda, SignedTextPolicy::PdaBook, RentPolicy::SignedByOwner)?;
    let guarded = intent.guarded_accounts()?.iter().map(AccountView::address);
    operation.check_end(shape, guarded, &scope.roles())?;

    Ok(intent)
}

fn passed_account(view: &AccountView) -> PassedAccount {
    PassedAccount {
        address: *view.address(),
        executable: view.executable(),
        writable: view.is_writable(),
        new_signer: FreshAccount::of(view).is_some(),
    }
}

fn registry_data(accounts: &[AccountView], index: usize) -> Result<pinocchio::account::Ref<'_, [u8]>> {
    let view = accounts.get(index).ok_or(ProgramError::NotEnoughAccountKeys)?;
    require!(view.owned_by(&REGISTRY), ProgramError::InvalidAccountOwner);

    view.try_borrow()
}
