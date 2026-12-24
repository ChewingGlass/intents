//! The accounts of Vector's `Verify`, which name the cluster's Vector program.

#[doc(hidden)]
#[macro_export]
macro_rules! __stamp_vector {
    () => {
        pub mod vector {
            use anchor_lang::prelude::*;
            use $crate::account::{AddressOnly, NonceOrVector, VectorAccount};
            use $crate::instructions::VerifyAccounts;

            use super::Verifier;

            /// Vector's `Verify`. `text_verifier::instructions::verify` gives its rules.
            #[derive(Accounts)]
            pub struct Verify {
                pub vector: VectorAccount<Verifier>,
                /// The message that the transaction signs, an address with no account. `Advance` checks it.
                pub message: AddressOnly,
                /// `Verify` reads the transaction around it, so it refuses a CPI.
                #[account(constraint = $crate::instructions::is_top_level() @ ProgramError::InvalidInstructionData)]
                pub instructions: Sysvar<SysvarInstructions>,
                /// The nonce that `Advance` moves.
                pub nonce_or_vector: NonceOrVector<Verifier>,
            }

            pub fn verify(ctx: &mut Context<Verify>) -> Result<()> {
                let remaining = ctx.remaining_accounts();
                let Verify { vector, instructions, nonce_or_vector, .. } = &ctx.accounts;

                $crate::instructions::verify(&VerifyAccounts { vector, instructions, nonce_or_vector, remaining })
            }
        }

        pub use vector::*;
    };
}
