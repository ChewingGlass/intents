//! The builder library. A builder is an instruction that returns the instructions of one operation,
//! in the layouts of `intents_spec::builder`. The service simulates it, and the registry calls
//! it by CPI. The library writes the layouts and picks the mode, so a builder author writes only the
//! operation, the same way for both modes:
//!
//! ```
//! use pinocchio::{account::AccountView, address::Address, error::ProgramError};
//! use intents_builder::refusal::{common::Common, finish, Stop};
//! use intents_builder::{Build, Meta};
//!
//! /// `accounts` are the accounts after the implementation's. An Anchor v2 handler calls
//! /// [`Build::from_context`] instead.
//! /// `bumps` is the argument that the implementation passes as `{builder.bumps}`.
//! fn build_transfer(
//!     program_id: &Address,
//!     accounts: &[AccountView],
//!     bumps: &[u8],
//!     owner: &Address,
//!     mint: &Address,
//!     token_program: &Address,
//! ) -> Result<(), ProgramError> {
//!     let mut build = Build::new(program_id, 5, accounts, bumps)?;
//!     let built = transfer(&mut build, owner, mint, token_program);
//!
//!     finish(built, build)
//! }
//!
//! fn transfer(build: &mut Build<'_>, owner: &Address, mint: &Address, token_program: &Address) -> Result<(), Stop<Common>> {
//!     let owner_account = build.associated_token_address(owner, mint, token_program)?;
//!     let [hook_account] = build.require(&[Address::new_from_array([7; 32])])?;
//!
//!     build.create_associated_token_account_idempotent_at(&owner_account, owner, mint, token_program)?;
//!     let metas = [Meta::writable(&owner_account), Meta::writable(hook_account.address())];
//!     build.instruction(token_program, &metas, &[12])?;
//!
//!     Ok(())
//! }
//! ```
//!
//! - A handler makes the build with [`Build::from_context`], builds in a function that returns
//!   `Result<(), Stop<R>>` with the builder's refusals ([`refusals!`]), and ends with
//!   [`refusal::finish`]. It writes its outputs once with [`Build::outputs`], from a struct that
//!   [`outputs!`] declares with the interface's outputs.
//! - The accounts after the implementation's are the implementation's accounts again, the accounts
//!   of earlier rounds, the accounts that sign the intent, then one last account. The first byte of
//!   `{builder.bumps}` counts the signing accounts. A builder reads the earlier accounts with [`Build::earlier_accounts`] or
//!   [`Build::require_accounts`], and finds an account in the remaining accounts only by its
//!   address. It never reads them by position, such as all accounts before the last one, because
//!   the signing accounts sit between the earlier accounts and the last account.
//! - A `BuiltV1` names each program and account by its position in the builder instruction's
//!   accounts, and any other address inline. The rent payer's placeholder is the last account. Both
//!   modes give the same result for the same accounts.
//! - In staged mode, a top-level instruction that only a simulation sends, the last account is
//!   scratch. `finish` writes the result there, and a `ResultPointerV1` in return data. Scratch
//!   signs the call, so it is never a PDA of the builder.
//! - In executed mode, under CPI, the last account is the rent payer, and the registry runs the
//!   built instructions. When the caller passes the result account writable, `finish` writes the
//!   `BuiltV1` there, and a `ResultPointerV1` in return data. Otherwise it writes the `BuiltV1` in
//!   return data, and a result past 1,024 bytes fails.
//! - `require_accounts` returns accounts that the static language cannot derive. In staged mode an
//!   account that the caller did not pass stops the build with `Stop::Pending`. `refusal::finish`
//!   then ends the round with `MoreAccounts`, and the service calls again with it. In executed mode
//!   it is an error, because the registry passes the last round's accounts.
//! - A builder never names the fee payer. It names the rent payer only where the payer funds a new
//!   account: through a funded-create helper such as [`Build::create_account_funded_by_payer`], or
//!   with [`Meta::rent_payer`] in a slot that the implementation declares in `funderSlots`.
//!   `Build::instruction` refuses a rent payer that `Meta::rent_payer` did not place, and the
//!   registry and the planner refuse one outside a declared slot. A builder can also name the rent
//!   payer's address as an input, such as an owner who pays the rent.
//! - A transaction gives each key one signer role, and a Vector passthrough signs each entry of its
//!   authority. So the result gives the signer role to each entry of an address that signs at one
//!   entry of the build, or that a signing account holds. The registry runs each entry with that
//!   role. A builder never states the signer role of an address that signs the intent.
//! - [`account::is_uninitialized`] and [`token::token_slot`] tell an account that a program has not created yet
//!   from one that it has, by the owner and the data. An address that holds only lamports is not
//!   created yet, because a create allocates and assigns over the lamports.
//! - [`Build::program_address`] and [`Build::associated_token_address`] derive addresses with a
//!   search for the canonical bump.
//! - [`Build::stated`] records a choice in staged mode, and the registry passes it back in
//!   `{builder.bumps}`. A byte that is missing or left over fails the builder.
//!   [`Build::output_stated`] records a value that the text prints.
//! - [`wrapped_sol::Side`] is a token of an operation, or SOL through a temporary wrapped SOL
//!   account.
//!
//! The programs build without link-time optimization. A program can inline a function of this
//! crate only when the function is `#[inline]`, so the functions that the programs call most have
//! the attribute.

#![no_std]

#[cfg(feature = "pin")]
extern crate std;

extern crate alloc;

pub mod address;
mod build;
mod error;
mod layout;
mod meta;
#[cfg(not(target_os = "solana"))]
pub mod offchain;
mod outputs;
#[cfg(feature = "pin")]
pub mod pin;
pub mod programs;
pub mod refusal;
mod result_account;
mod system;
pub mod text;
pub mod token;
#[cfg(feature = "token2022")]
pub mod token2022;
pub mod wrapped_sol;

pub use build::{Build, Stated, StatedValue};
pub use error::BuildError;
pub use intents_accounts::{account, loader, ProgramHasher};
pub use intents_spec::AccountRole;
pub use meta::{Meta, RENT_PAYER};
pub use outputs::{OutputField, OutputValue, Outputs, Wire};
pub use system::{CreateAccount, CreateAccountWithSeed};
