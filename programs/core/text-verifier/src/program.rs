//! `program!`, which stamps the parts of a verifier that Anchor ties to `crate::ID`.

/// Stamps the program's `Verifier` and cluster, the accounts structs that name the program or its
/// cluster, the handlers of the pause, and the entrypoint. Call it once at the crate root, after
/// `declare_id!`, with the program's `SignatureScheme`.
#[macro_export]
#[allow(clippy::crate_in_macro_def, reason = "the stamped items belong to the calling program")]
macro_rules! program {
    ($scheme:ty) => {
        /// The program, as the handlers of `text_verifier` see it.
        pub struct Verifier;

        impl $crate::VerifierProgram for Verifier {
            type Scheme = $scheme;
            type RegistryAccounts = pause::RegistryAccounts;

            const ID: anchor_lang::prelude::Address = crate::ID;
            const CLUSTER: $crate::__private::Cluster = CLUSTER;
        }

        #[cfg(all(feature = "devnet", feature = "mainnet"))]
        compile_error!("Select one cluster: `devnet` or `mainnet`.");
        #[cfg(feature = "devnet")]
        pub const CLUSTER: $crate::__private::Cluster = $crate::__private::Cluster::Devnet;
        #[cfg(feature = "mainnet")]
        pub const CLUSTER: $crate::__private::Cluster = $crate::__private::Cluster::Mainnet;
        // A build without a cluster feature signs `Network: localnet`. A deployed program must not use it.
        #[cfg(not(any(feature = "devnet", feature = "mainnet")))]
        pub const CLUSTER: $crate::__private::Cluster = $crate::__private::Cluster::Localnet;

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

        pub mod state {
            use anchor_lang::prelude::*;
            pub use $crate::state::{PausedUntil, PAUSE_SEED};

            const VERSION: u8 = 1;
            const RESERVED_LEN: usize = 6;

            #[account]
            pub struct PauseV1 {
                pub version: u8,
                /// The slot at which the last pause ends, or zero before the first pause.
                pub paused_until: PodU64,
                pub authority: Address,
                pub admin: Address,
                pub reserved: [u8; RESERVED_LEN],
            }

            const _: () = assert!(core::mem::size_of::<PauseV1>() == 79);
            const _: () = assert!(core::mem::align_of::<PauseV1>() == 1);
            const _: () = assert!(core::mem::offset_of!(PauseV1, paused_until) == 1);
            const _: () = assert!(core::mem::offset_of!(PauseV1, authority) == 9);
            const _: () = assert!(core::mem::offset_of!(PauseV1, admin) == 41);
            const _: () = assert!(core::mem::offset_of!(PauseV1, reserved) == 73);

            impl PauseV1 {
                pub fn new(authority: Address, admin: Address) -> Self {
                    Self {
                        version: VERSION,
                        paused_until: PodU64::from(PausedUntil::NEVER.slot()),
                        authority,
                        admin,
                        reserved: [0; RESERVED_LEN],
                    }
                }

                /// The stored pause. A pause of another version, or with reserved bytes that are
                /// not zero, is no pause of this program.
                pub fn paused_until(&self) -> Result<PausedUntil> {
                    require!(
                        self.version == VERSION && self.reserved == [0; RESERVED_LEN],
                        ProgramError::InvalidAccountData
                    );

                    Ok(PausedUntil::of(self.paused_until.get()))
                }

                /// Whether the verifier runs at the current slot.
                pub fn running(&self) -> Result<bool> {
                    Ok(self.paused_until()?.running(Clock::get()?.slot))
                }

                pub fn may_pause(&self, key: &Address) -> bool {
                    [self.authority, self.admin].contains(key)
                }
            }
        }

        pub mod pause {
            use anchor_lang::prelude::*;
            use $crate::__private::LOADER;
            use $crate::account::{Loaded, ProgramData, Registry};
            use $crate::error::VectorTextError;
            use $crate::instructions::{stored_upgrade_authority, InitializePauseArgs};

            use $crate::state::is_role_key;

            use super::state::{PauseV1, PAUSE_SEED};

            /// The accounts that an intent and a relayed cancel need to call the registry.
            #[derive(Accounts)]
            pub struct RegistryAccounts {
                #[account(seeds = [PAUSE_SEED], bump, constraint = pause.running()? @ VectorTextError::Paused)]
                pub pause: Account<PauseV1>,
                pub registry: Program<Registry>,
            }

            /// Only the upgrade authority creates the pause, so no one can claim it after deployment.
            #[derive(Accounts)]
            #[instruction(args: InitializePauseArgs)]
            pub struct InitializePause {
                #[account(mut)]
                pub payer: Signer,
                pub upgrade: Nested<UpgradeAuthority>,
                #[account(
                    init,
                    payer = payer,
                    seeds = [PAUSE_SEED],
                    bump,
                    constraint = is_role_key(&args.authority) && is_role_key(&args.admin) @ ProgramError::InvalidArgument
                )]
                pub pause: Account<PauseV1>,
                pub system_program: Program<System>,
            }

            /// The signer is the upgrade authority that the verifier's program data account stores.
            #[derive(Accounts)]
            pub struct UpgradeAuthority {
                #[account(address = stored_upgrade_authority(&program_data)? @ ProgramError::MissingRequiredSignature)]
                pub authority: Signer,
                #[account(seeds = [crate::ID.as_ref()], seeds::program = LOADER, bump)]
                pub program_data: Loaded<ProgramData>,
            }

            /// The pause authority or the admin starts a pause, which ends by itself.
            #[derive(Accounts)]
            pub struct Pause {
                #[account(mut, seeds = [PAUSE_SEED], bump)]
                pub pause: Account<PauseV1>,
                #[account(constraint = pause.may_pause(authority.address()) @ ProgramError::MissingRequiredSignature)]
                pub authority: Signer,
            }

            /// Only the admin ends a pause early, so a stolen pause authority cannot end a pause.
            #[derive(Accounts)]
            pub struct Unpause {
                #[account(mut, seeds = [PAUSE_SEED], bump)]
                pub pause: Account<PauseV1>,
                #[account(address = pause.admin @ ProgramError::MissingRequiredSignature)]
                pub admin: Signer,
            }

            /// The admin names the pause authority.
            #[derive(Accounts)]
            #[instruction(authority: Address)]
            pub struct SetPauseAuthority {
                #[account(mut, seeds = [PAUSE_SEED], bump, constraint = is_role_key(&authority) @ ProgramError::InvalidArgument)]
                pub pause: Account<PauseV1>,
                #[account(address = pause.admin @ ProgramError::MissingRequiredSignature)]
                pub admin: Signer,
            }

            /// The upgrade authority names the admin, which recovers a lost admin key.
            #[derive(Accounts)]
            #[instruction(admin: Address)]
            pub struct SetPauseAdmin {
                #[account(mut, seeds = [PAUSE_SEED], bump, constraint = is_role_key(&admin) @ ProgramError::InvalidArgument)]
                pub pause: Account<PauseV1>,
                pub upgrade: Nested<UpgradeAuthority>,
            }

            pub fn initialize_pause(ctx: &mut Context<InitializePause>, args: InitializePauseArgs) -> Result<()> {
                *ctx.accounts.pause = PauseV1::new(args.authority, args.admin);

                Ok(())
            }

            pub fn pause(ctx: &mut Context<Pause>) -> Result<()> {
                let paused = ctx.accounts.pause.paused_until()?.start(Clock::get()?.slot)?;
                ctx.accounts.pause.paused_until = PodU64::from(paused.slot());

                Ok(())
            }

            pub fn unpause(ctx: &mut Context<Unpause>) -> Result<()> {
                let ended = ctx.accounts.pause.paused_until()?.end(Clock::get()?.slot);
                ctx.accounts.pause.paused_until = PodU64::from(ended.slot());

                Ok(())
            }

            pub fn set_pause_authority(ctx: &mut Context<SetPauseAuthority>, authority: Address) -> Result<()> {
                ctx.accounts.pause.authority = authority;

                Ok(())
            }

            pub fn set_pause_admin(ctx: &mut Context<SetPauseAdmin>, admin: Address) -> Result<()> {
                ctx.accounts.pause.admin = admin;

                Ok(())
            }
        }

        pub use pause::*;

        /// The program's entrypoint. Vector's `Initialize` calls `Expand` with the Vector account and
        /// no data, so no Anchor discriminator can match it. This entrypoint answers `Expand` and
        /// sends every other instruction to Anchor's dispatch. A crate that calls the verifier by CPI
        /// turns on `cpi`, so it links its own entrypoint and allocator.
        #[cfg(all(target_os = "solana", not(feature = "cpi")))]
        #[allow(unsafe_code, reason = "an entrypoint reads the runtime's input region")]
        mod entrypoint {
            use core::mem::MaybeUninit;

            use anchor_lang::prelude::*;
            use anchor_lang::AccountCursor;

            anchor_lang::pinocchio::default_allocator!();
            anchor_lang::pinocchio::default_panic_handler!();

            /// # Safety
            ///
            /// The loader calls it with the input region and the instruction data, as SIMD-0321 lays
            /// them out.
            #[no_mangle]
            pub unsafe extern "C" fn entrypoint(input: *mut u8, instruction_data: *const u8) -> u64 {
                // SAFETY: the loader writes the length of the instruction data in the 8 bytes before it.
                let data_len = unsafe { instruction_data.sub(8).cast::<u64>().read_unaligned() };
                if data_len != 0 {
                    // SAFETY: the arguments are the loader's, unchanged.
                    return unsafe { crate::__anchor_dispatch(input, instruction_data) };
                }

                // SAFETY: the input region starts with the number of accounts.
                let account_count = unsafe { input.cast::<u64>().read_unaligned() };
                if account_count != 1 {
                    return u64::from(ProgramError::InvalidInstructionData);
                }

                let mut lookup = [MaybeUninit::<AccountView>::uninit()];
                // SAFETY: the region holds one account, and the cursor writes its view to `lookup`.
                let vector = unsafe { AccountCursor::new(input, lookup.as_mut_ptr().cast()).next() };

                let expanded = $crate::account::VectorAccount::<super::Verifier>::load(vector)
                    .and_then(|vector| $crate::instructions::expand(&vector));

                match expanded {
                    Ok(()) => 0,
                    Err(error) => u64::from(error),
                }
            }
        }
    };
}
