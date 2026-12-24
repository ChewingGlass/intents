//! The signature buffer account of a scheme with a long signature, and the handlers that open,
//! write and close it.

#[doc(hidden)]
#[macro_export]
#[allow(clippy::crate_in_macro_def, reason = "the stamped items belong to the calling program")]
macro_rules! __stamp_signature_buffer {
    () => {
        pub mod signature_buffer {
            use anchor_lang::prelude::*;
            use anchor_lang::IdlAccountType;
            use $crate::signature_buffer::{WriteSignatureBufferArgs, SIGNATURE_BUFFER_SEED};
            use $crate::{SignatureScheme, VerifierProgram};

            const SIGNATURE: $crate::__private::SignatureLocation =
                <<super::Verifier as VerifierProgram>::Scheme as SignatureScheme>::SIGNATURE;

            /// The signature's bytes and nothing else, so `Verify` and the relay know a buffer by its
            /// owner and its length.
            #[derive(Clone, Copy, anchor_lang::bytemuck::Pod, anchor_lang::bytemuck::Zeroable)]
            #[bytemuck(crate = "anchor_lang::bytemuck")]
            #[repr(transparent)]
            pub struct SignatureBuffer(pub [u8; SIGNATURE.signature_len()]);

            impl Owner for SignatureBuffer {
                const OWNER: Address = crate::ID;
            }

            impl Discriminator for SignatureBuffer {
                const DISCRIMINATOR: &'static [u8] = &[];
            }

            impl IdlAccountType for SignatureBuffer {}

            // `Verify` loads a buffer by its owner and the length that the scheme states.
            const _: () = assert!(<SignatureBuffer as Discriminator>::DISCRIMINATOR.is_empty());
            const _: () = assert!(matches!(
                SIGNATURE.buffer_len(),
                Some(len) if len == core::mem::size_of::<SignatureBuffer>()
            ));

            /// Creates the writer's signature buffer, which holds a signature too long for its `Verify`.
            #[derive(Accounts)]
            pub struct OpenSignatureBuffer {
                #[account(mut)]
                pub writer: Signer,
                #[account(init, payer = writer, seeds = [SIGNATURE_BUFFER_SEED, writer.address().as_ref()], bump)]
                pub buffer: Account<SignatureBuffer>,
                pub system_program: Program<System>,
            }

            /// Only the writer changes its buffer.
            #[derive(Accounts)]
            pub struct WriteSignatureBuffer {
                pub writer: Signer,
                #[account(mut, seeds = [SIGNATURE_BUFFER_SEED, writer.address().as_ref()], bump)]
                pub buffer: Account<SignatureBuffer>,
            }

            /// The writer closes its buffer for the rent.
            #[derive(Accounts)]
            pub struct CloseSignatureBuffer {
                #[account(mut)]
                pub writer: Signer,
                #[account(mut, close = writer, seeds = [SIGNATURE_BUFFER_SEED, writer.address().as_ref()], bump)]
                pub buffer: Account<SignatureBuffer>,
            }

            pub fn open_signature_buffer(_ctx: &mut Context<OpenSignatureBuffer>) -> Result<()> {
                Ok(())
            }

            pub fn write_signature_buffer(
                ctx: &mut Context<WriteSignatureBuffer>,
                args: WriteSignatureBufferArgs<'_>,
            ) -> Result<()> {
                let SignatureBuffer(signature) = &mut *ctx.accounts.buffer;

                args.write_into(signature)
            }

            pub fn close_signature_buffer(_ctx: &mut Context<CloseSignatureBuffer>) -> Result<()> {
                Ok(())
            }
        }

        pub use signature_buffer::*;
    };
}
