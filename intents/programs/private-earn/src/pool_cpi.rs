use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::PrivateEarnError;

const POOL_PAYER: usize = 0;

#[derive(Clone, Copy)]
pub(crate) enum OuterSigners {
    Payer,
    #[cfg(feature = "test-private")]
    Shield(ShieldDepositor),
}

#[cfg(feature = "test-private")]
#[derive(Clone, Copy)]
pub(crate) struct ShieldDepositor {
    position: usize,
}

#[cfg(feature = "test-private")]
impl ShieldDepositor {
    pub(crate) fn from_leg(pool: &[AccountView], depositor: &AccountView) -> Result<Self> {
        let position = pool.len().checked_sub(3).ok_or(PrivateEarnError::WrongAccount)?;
        let account = pool.get(position).ok_or(PrivateEarnError::WrongAccount)?;
        require!(account.address() == depositor.address() && account.is_signer(), PrivateEarnError::WrongAccount);

        Ok(Self { position })
    }
}

impl OuterSigners {
    fn permits(self, position: usize) -> bool {
        match self {
            Self::Payer => position == POOL_PAYER,
            #[cfg(feature = "test-private")]
            Self::Shield(depositor) => position == POOL_PAYER || position == depositor.position,
        }
    }

    fn validate(self, accounts: &[AccountView]) -> Result<()> {
        for (position, signer) in accounts.iter().enumerate() {
            if self.permits(position) && signer.is_signer() {
                let aliases = accounts
                    .iter()
                    .enumerate()
                    .any(|(position, account)| account.address() == signer.address() && !self.permits(position));
                require!(!aliases, PrivateEarnError::WrongAccount);
            }
        }

        Ok(())
    }
}

/// The runtime merges signer roles for repeated addresses. Only validated signer roles may repeat.
pub(crate) fn invoke_signed(
    program: &Address,
    accounts: &[AccountView],
    data: &[u8],
    signers: &[&[&[u8]]],
    outer: OuterSigners,
) -> Result<()> {
    outer.validate(accounts)?;

    let pdas = signers.iter().map(|seeds| create_program_address(seeds, &crate::ID)).collect::<Result<Vec<_>>>()?;
    let metas: Vec<InstructionAccount<'_>> = (0..)
        .zip(accounts)
        .map(|(at, view)| {
            let is_signer = (outer.permits(at) && view.is_signer()) || pdas.contains(view.address());

            InstructionAccount::new(view.address(), view.is_writable(), is_signer)
        })
        .collect();
    let instruction = InstructionView { program_id: program, accounts: &metas, data };
    let seeds: Vec<Vec<Seed<'_>>> =
        signers.iter().map(|seeds| seeds.iter().map(|seed| Seed::from(*seed)).collect()).collect();
    let signers: Vec<Signer<'_, '_>> = seeds.iter().map(|seeds| Signer::from(seeds.as_slice())).collect();

    invoke_signed_with_slice(&instruction, accounts, &signers)
}

#[cfg(all(test, feature = "test-private"))]
mod tests {
    use anchor_lang::testing::AccountBuffer;

    use super::*;

    #[test]
    fn shield_allows_the_payer_and_the_depositor_only() -> Result<()> {
        let payer = AccountBuffer::<128>::new();
        payer.init([1; 32], [0; 32], 0, true, true, false);
        let depositor = AccountBuffer::<128>::new();
        depositor.init([2; 32], [0; 32], 0, true, false, false);
        let other = AccountBuffer::<128>::new();
        other.init([3; 32], [0; 32], 0, false, false, false);

        #[allow(unsafe_code, reason = "the initialized test buffers outlive the account views")]
        // SAFETY: The initialized buffers outlive all views.
        let [payer, depositor, other] = unsafe { [payer.view(), depositor.view(), other.view()] };
        let accounts = [payer, other, depositor, other, other];
        let roles = OuterSigners::Shield(ShieldDepositor::from_leg(&accounts, &depositor)?);

        assert!(roles.permits(0));
        assert!(roles.permits(2));
        assert!(!roles.permits(1));
        assert!(roles.validate(&accounts).is_ok());

        let repeated = [payer, depositor, depositor, other, other];
        assert!(roles.validate(&repeated).is_err());

        Ok(())
    }
}
