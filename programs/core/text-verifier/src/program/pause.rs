//! The pause account, the accounts that hold it, and the handlers of the pause.

#[doc(hidden)]
#[macro_export]
#[allow(clippy::crate_in_macro_def, reason = "the stamped items belong to the calling program")]
macro_rules! __stamp_pause {
    ($pause_bump:literal) => {
        pub mod state {
            use anchor_lang::prelude::*;
            pub use $crate::state::{unix_now, PausedUntil, MAX_PAUSE_SECONDS, MIN_RUNNING_SECONDS, PAUSE_SEED};

            const VERSION: u8 = 1;
            const RESERVED_LEN: usize = 6;

            #[account]
            pub struct PauseV1 {
                pub version: u8,
                /// The unix time at which the last pause ends, or zero before the first pause.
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

            /// The canonical bump of the pause. `derive_address_const` does not check the curve, so a
            /// test pins the bump against a search. A wrong pause fails with `ConstraintSeeds`, as it
            /// did when the accounts searched for the bump.
            pub const PAUSE_BUMP: u8 = $pause_bump;
            pub const PAUSE_ADDRESS: Address =
                Address::derive_address_const(&[PAUSE_SEED], Some(PAUSE_BUMP), &crate::ID);

            impl PauseV1 {
                pub fn new(authority: Address, admin: Address) -> Self {
                    Self {
                        version: VERSION,
                        paused_until: PodU64::from(PausedUntil::NEVER.unix_time()),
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

                /// Whether the verifier runs at the Clock's unix time.
                pub fn running(&self) -> Result<bool> {
                    Ok(self.paused_until()?.running(unix_now()?))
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

            use super::state::{unix_now, PauseV1, PAUSE_ADDRESS, PAUSE_SEED};

            /// The accounts that an intent and a relayed cancel need to call the registry.
            #[derive(Accounts)]
            pub struct RegistryAccounts {
                #[account(address = PAUSE_ADDRESS @ ErrorCode::ConstraintSeeds, constraint = pause.running()? @ VectorTextError::Paused)]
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
                #[account(mut, address = PAUSE_ADDRESS @ ErrorCode::ConstraintSeeds)]
                pub pause: Account<PauseV1>,
                #[account(constraint = pause.may_pause(authority.address()) @ ProgramError::MissingRequiredSignature)]
                pub authority: Signer,
            }

            /// Only the admin ends a pause early, so a stolen pause authority cannot end a pause.
            #[derive(Accounts)]
            pub struct Unpause {
                #[account(mut, address = PAUSE_ADDRESS @ ErrorCode::ConstraintSeeds)]
                pub pause: Account<PauseV1>,
                #[account(address = pause.admin @ ProgramError::MissingRequiredSignature)]
                pub admin: Signer,
            }

            /// The admin names the pause authority.
            #[derive(Accounts)]
            #[instruction(authority: Address)]
            pub struct SetPauseAuthority {
                #[account(mut, address = PAUSE_ADDRESS @ ErrorCode::ConstraintSeeds, constraint = is_role_key(&authority) @ ProgramError::InvalidArgument)]
                pub pause: Account<PauseV1>,
                #[account(address = pause.admin @ ProgramError::MissingRequiredSignature)]
                pub admin: Signer,
            }

            /// The upgrade authority names the admin, which recovers a lost admin key.
            #[derive(Accounts)]
            #[instruction(admin: Address)]
            pub struct SetPauseAdmin {
                #[account(mut, address = PAUSE_ADDRESS @ ErrorCode::ConstraintSeeds, constraint = is_role_key(&admin) @ ProgramError::InvalidArgument)]
                pub pause: Account<PauseV1>,
                pub upgrade: Nested<UpgradeAuthority>,
            }

            pub fn initialize_pause(ctx: &mut Context<InitializePause>, args: InitializePauseArgs) -> Result<()> {
                *ctx.accounts.pause = PauseV1::new(args.authority, args.admin);

                Ok(())
            }

            pub fn pause(ctx: &mut Context<Pause>) -> Result<()> {
                let paused = ctx.accounts.pause.paused_until()?.start(unix_now()?)?;
                ctx.accounts.pause.paused_until = PodU64::from(paused.unix_time());

                Ok(())
            }

            pub fn unpause(ctx: &mut Context<Unpause>) -> Result<()> {
                let ended = ctx.accounts.pause.paused_until()?.end(unix_now()?);
                ctx.accounts.pause.paused_until = PodU64::from(ended.unix_time());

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

        #[cfg(test)]
        mod pause_address {
            use anchor_lang::prelude::Address;

            use super::state::{PAUSE_ADDRESS, PAUSE_BUMP, PAUSE_SEED};

            #[test]
            fn the_pause_address_is_the_canonical_program_address_of_its_seed() {
                let searched = anchor_lang::find_program_address(&[b"pause"], &crate::ID);

                assert_eq!(PAUSE_SEED, b"pause");
                assert_eq!((PAUSE_ADDRESS, PAUSE_BUMP), searched);
            }
        }
    };
}
