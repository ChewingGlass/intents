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

            const ID: anchor_lang::prelude::Address = crate::ID;
            const CLUSTER: $crate::__private::Cluster = CLUSTER;

            fn require_running(accounts: &[anchor_lang::prelude::AccountView]) -> anchor_lang::prelude::Result<()> {
                <pause::PauseGate as anchor_lang::prelude::TryAccounts>::try_accounts(&crate::ID, accounts, &[])
                    .map(|_| ())
            }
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
            use anchor_lang::pinocchio::error::ProgramError::InvalidArgument;
            use anchor_lang::prelude::*;
            use $crate::__private::{INSTRUCTIONS_SYSVAR, REGISTRY};
            use $crate::instructions::{BeginFlowStepAccounts, VerifyAccounts, VERIFY_ACCOUNTS_LEN};
            use $crate::VerifierProgram;

            use super::Verifier;

            const VECTOR_PROGRAM: Address = <Verifier as VerifierProgram>::VECTOR_PROGRAM;

            /// Vector's `Verify`. `text_verifier::instructions::verify` gives its rules.
            #[derive(Accounts)]
            pub struct Verify {
                #[account(owner = VECTOR_PROGRAM @ ProgramError::InvalidAccountOwner)]
                pub vector: UncheckedAccount,
                /// The message that the transaction signs, an address with no account. `Advance` checks it.
                pub message: UncheckedAccount,
                #[account(address = INSTRUCTIONS_SYSVAR @ ProgramError::UnsupportedSysvar)]
                pub instructions: UncheckedAccount,
            }

            const _: () = assert!(<Verify as TryAccounts>::HEADER_SIZE == VERIFY_ACCOUNTS_LEN);

            /// A later step of a flow. `text_verifier::instructions::begin_flow_step` gives its rules.
            #[derive(Accounts)]
            #[allow(dead_code, reason = "only the constraints read the registry")]
            pub struct BeginFlowStep {
                #[account(owner = VECTOR_PROGRAM @ ProgramError::InvalidAccountOwner)]
                pub vector: UncheckedAccount,
                #[account(address = INSTRUCTIONS_SYSVAR @ ProgramError::UnsupportedSysvar)]
                pub instructions: UncheckedAccount,
                #[account(address = REGISTRY @ InvalidArgument, constraint = registry.executable() @ InvalidArgument)]
                pub registry: UncheckedAccount,
                pub nonce_or_vector: UncheckedAccount,
            }

            impl $crate::instructions::VerifyAccountsStruct for Verify {
                fn verify_accounts(&self) -> VerifyAccounts<'_> {
                    VerifyAccounts { vector: self.vector.account(), instructions: self.instructions.account() }
                }
            }

            impl $crate::instructions::BeginFlowStepAccountsStruct for BeginFlowStep {
                fn begin_flow_step_accounts(&self) -> BeginFlowStepAccounts<'_> {
                    BeginFlowStepAccounts {
                        vector: self.vector.account(),
                        instructions: self.instructions.account(),
                        nonce_or_vector: self.nonce_or_vector.account(),
                    }
                }
            }
        }

        pub use vector::*;

        pub mod state {
            use anchor_lang::prelude::*;
            pub use $crate::state::{require_key, PAUSE_SEED};

            const VERSION: u8 = 1;
            const RESERVED_LEN: usize = 6;

            #[account]
            pub struct PauseV1 {
                pub version: u8,
                pub paused: PodBool,
                pub authority: Address,
                pub admin: Address,
                pub reserved: [u8; RESERVED_LEN],
            }

            const _: () = assert!(core::mem::size_of::<PauseV1>() == 72);
            const _: () = assert!(core::mem::align_of::<PauseV1>() == 1);
            const _: () = assert!(core::mem::offset_of!(PauseV1, paused) == 1);
            const _: () = assert!(core::mem::offset_of!(PauseV1, authority) == 2);
            const _: () = assert!(core::mem::offset_of!(PauseV1, admin) == 34);
            const _: () = assert!(core::mem::offset_of!(PauseV1, reserved) == 66);

            impl PauseV1 {
                pub fn new(authority: Address, admin: Address) -> Self {
                    Self {
                        version: VERSION,
                        paused: PodBool::from(false),
                        authority,
                        admin,
                        reserved: [0; RESERVED_LEN],
                    }
                }

                /// Whether the verifier runs. A pause of another version, or with reserved bytes
                /// that are not zero, is no pause of this program.
                pub fn running(&self) -> Result<bool> {
                    require!(
                        self.version == VERSION && self.reserved == [0; RESERVED_LEN],
                        ProgramError::InvalidAccountData
                    );

                    Ok(!self.paused.get())
                }
            }
        }

        pub mod pause {
            use anchor_lang::pinocchio::error::ProgramError::InvalidAccountData;
            use anchor_lang::prelude::*;
            use $crate::error::VectorTextError;
            use $crate::instructions::{stored_upgrade_authority, InitializePauseArgs, LOADER_ID};

            use super::state::{PauseV1, PAUSE_SEED};

            /// The pause that an intent and a relayed cancel read before their own accounts.
            #[derive(Accounts)]
            #[allow(dead_code, reason = "only the constraints read these accounts")]
            pub struct PauseGate {
                #[account(seeds = [PAUSE_SEED], bump, constraint = pause.running()? @ VectorTextError::Paused)]
                pub pause: Account<PauseV1>,
            }

            /// Only the upgrade authority creates the pause, so no one can claim it after deployment.
            #[derive(Accounts)]
            pub struct InitializePause {
                #[account(mut)]
                pub payer: Signer,
                pub upgrade: Nested<UpgradeAuthority>,
                #[account(init, payer = payer, seeds = [PAUSE_SEED], bump)]
                pub pause: Account<PauseV1>,
                pub system_program: Program<System>,
            }

            /// The signer is the upgrade authority that the verifier's program data account stores.
            #[derive(Accounts)]
            pub struct UpgradeAuthority {
                #[account(address = stored_upgrade_authority(&program_data)? @ ProgramError::MissingRequiredSignature)]
                pub authority: Signer,
                #[account(address = program_data_address() @ InvalidAccountData, owner = LOADER_ID @ InvalidAccountData)]
                pub program_data: UncheckedAccount,
            }

            /// The pause authority or the admin sets the pause.
            #[derive(Accounts)]
            pub struct Pause {
                #[account(mut, seeds = [PAUSE_SEED], bump)]
                pub pause: Account<PauseV1>,
                #[account(
                    constraint = [pause.authority, pause.admin].contains(authority.address())
                        @ ProgramError::MissingRequiredSignature
                )]
                pub authority: Signer,
            }

            /// Only the admin clears the pause, so a stolen pause authority cannot end a pause.
            #[derive(Accounts)]
            pub struct Unpause {
                #[account(mut, seeds = [PAUSE_SEED], bump)]
                pub pause: Account<PauseV1>,
                #[account(address = pause.admin @ ProgramError::MissingRequiredSignature)]
                pub admin: Signer,
            }

            /// The admin names the pause authority.
            #[derive(Accounts)]
            pub struct SetPauseAuthority {
                #[account(mut, seeds = [PAUSE_SEED], bump)]
                pub pause: Account<PauseV1>,
                #[account(address = pause.admin @ ProgramError::MissingRequiredSignature)]
                pub admin: Signer,
            }

            /// The upgrade authority names the admin, which recovers a lost admin key.
            #[derive(Accounts)]
            pub struct SetPauseAdmin {
                #[account(mut, seeds = [PAUSE_SEED], bump)]
                pub pause: Account<PauseV1>,
                pub upgrade: Nested<UpgradeAuthority>,
            }

            fn program_data_address() -> Address {
                $crate::instructions::program_data_address(&crate::ID)
            }

            pub fn initialize_pause(ctx: &mut Context<InitializePause>, args: InitializePauseArgs) -> Result<()> {
                *ctx.accounts.pause = PauseV1::new(args.authority, args.admin);

                Ok(())
            }

            pub fn pause(ctx: &mut Context<Pause>) -> Result<()> {
                ctx.accounts.pause.paused = PodBool::from(true);

                Ok(())
            }

            pub fn unpause(ctx: &mut Context<Unpause>) -> Result<()> {
                ctx.accounts.pause.paused = PodBool::from(false);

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

                match $crate::instructions::expand::<super::Verifier>(&vector) {
                    Ok(()) => 0,
                    Err(error) => u64::from(error),
                }
            }
        }
    };
}
