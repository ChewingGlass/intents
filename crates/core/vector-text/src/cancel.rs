//! A cancel moves one nonce of a wallet. Each lane's text hashes the main nonce, so a cancel of the
//! main nonce stops every unsent text. A cancel of a lane stops only that lane's texts. An unpaid
//! cancel reads neither the scope nor the pause: it moves no funds, and an owner must be able to stop
//! signed texts during an incident.
//!
//! A relayed cancel also pays the relay fee from the vault, outside any registry check. It runs only
//! while the verifier runs, and only under an editable own scope with no guard: the owner's key is
//! that scope's authority, and an intent under it can pay any relay fee. Any other scope limits the
//! key and refuses a relayed cancel. The owner then sends an unpaid cancel.

use intents_spec::registry::scope::{Scope, ScopeLock};
use intents_spec::Address as SpecAddress;
use solana_program_error::ProgramError;

use crate::error::VectorTextError;
use crate::passthrough::{Call, Passthrough, SigningMode};
use crate::relay;
use crate::shape::Shape;
use crate::text::RelayFee;
use crate::wallet::Wallet;

/// The fee transfer's program, source and recipient follow the sysvar and the wallet.
const FEE_PROGRAM_AT: usize = 2;
const FEE_RECIPIENT_AT: usize = 4;

/// The one System transfer of the `Passthrough` after the `Advance` of a relayed cancel.
pub struct CancelTransfer<'a> {
    transfer: Call<'a>,
}

impl<'a> CancelTransfer<'a> {
    pub fn read(shape: &Shape<'a>) -> Result<Self, ProgramError> {
        let passthrough = Passthrough::try_from(shape.operation.data())?;
        let mut calls = passthrough.calls();
        let (Some(transfer), None, SigningMode::System) = (calls.next().transpose()?, calls.next(), passthrough.mode)
        else {
            return Err(VectorTextError::CancelNotAlone.into());
        };

        Ok(Self { transfer })
    }

    /// The fee, which goes from the system wallet to a signer of the transaction.
    pub fn fee(self, shape: &Shape<'_>, wallet: &Wallet) -> Result<RelayFee, ProgramError> {
        let recipient = shape.operation.key(FEE_RECIPIENT_AT)?;
        let amount = relay::read(shape, self.transfer, FEE_PROGRAM_AT, wallet.system(), recipient)?;

        Ok(RelayFee { mint: SpecAddress::default(), amount, recipient: SpecAddress(recipient.to_bytes()) })
    }
}

/// Refuses the scope of a relayed cancel unless it is editable and has no guard. The caller checks
/// that the account is the wallet's own scope.
pub fn require_editable_unguarded_scope(data: &[u8]) -> Result<(), ProgramError> {
    let scope = Scope::parse(data).map_err(|_| ProgramError::InvalidAccountData)?;
    let unguarded = scope.header.guards().map_err(|_| ProgramError::InvalidAccountData)?.is_empty();
    let editable = matches!(scope.header.lock(), Ok(ScopeLock::Editable));

    (unguarded && editable).then_some(()).ok_or_else(|| VectorTextError::CancelRelayScope.into())
}
