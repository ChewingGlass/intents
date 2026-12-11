use anchor_lang::prelude::*;

use crate::BunkerError;

pub const PAUSE_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_PAUSE_SEED;
pub const MAX_PAUSE_SECONDS: i64 = 86_400;

/// The legacy pause has no expiry. It carries the pause authority across an upgrade.
#[account]
pub struct BunkerPauseV1 {
    pub pause_authority: Address,
    pub paused: PodBool,
}

#[account]
pub struct BunkerPauseV2 {
    pause_authority: Address,
    deadline: [u8; 8],
    version: u8,
    reserved: [u8; 7],
}

const _: () = {
    assert!(core::mem::size_of::<BunkerPauseV1>() == 33);
    assert!(core::mem::align_of::<BunkerPauseV1>() == 1);
    assert!(core::mem::offset_of!(BunkerPauseV1, pause_authority) == 0);
    assert!(core::mem::offset_of!(BunkerPauseV1, paused) == 32);
    assert!(core::mem::size_of::<BunkerPauseV2>() == 48);
    assert!(core::mem::align_of::<BunkerPauseV2>() == 1);
    assert!(core::mem::offset_of!(BunkerPauseV2, pause_authority) == 0);
    assert!(core::mem::offset_of!(BunkerPauseV2, deadline) == 32);
    assert!(core::mem::offset_of!(BunkerPauseV2, version) == 40);
    assert!(core::mem::offset_of!(BunkerPauseV2, reserved) == 41);
};

impl BunkerPauseV2 {
    pub(crate) fn inactive(authority: Address) -> Self {
        Self { pause_authority: authority, deadline: [0; 8], version: 2, reserved: [0; 7] }
    }

    pub(crate) fn started(authority: Address) -> Result<Self> {
        let deadline = Clock::get()?.unix_timestamp.checked_add(MAX_PAUSE_SECONDS).ok_or(BunkerError::BadData)?;

        Ok(Self { deadline: deadline.to_le_bytes(), ..Self::inactive(authority) })
    }

    pub(crate) fn write(self, pause: &UncheckedAccount, payer: &Signer) -> Result<()> {
        let mut account = *pause.account();
        if account.data_len() != Account::<Self>::INIT_SPACE {
            anchor_lang::realloc_account(&mut account, Account::<Self>::INIT_SPACE, payer.account(), true)?;
        }

        let mut data = account.try_borrow_mut()?;
        let (discriminator, body) = data.split_at_mut_checked(Self::DISCRIMINATOR.len()).ok_or(BunkerError::BadData)?;
        discriminator.copy_from_slice(Self::DISCRIMINATOR);
        body.copy_from_slice(bytemuck::bytes_of(&self));

        Ok(())
    }
}

pub(crate) enum Pause<'a> {
    Legacy(&'a BunkerPauseV1),
    Current(&'a BunkerPauseV2),
}

impl<'a> Pause<'a> {
    pub(crate) fn read(data: &'a [u8]) -> Result<Self> {
        let (discriminator, body) = data.split_first_chunk::<8>().ok_or(BunkerError::BadData)?;
        if discriminator == BunkerPauseV1::DISCRIMINATOR {
            let pause = bytemuck::try_from_bytes(body).map_err(|_| BunkerError::BadData)?;

            return Ok(Self::Legacy(pause));
        }

        require!(discriminator == BunkerPauseV2::DISCRIMINATOR, BunkerError::BadData);
        let pause: &BunkerPauseV2 = bytemuck::try_from_bytes(body).map_err(|_| BunkerError::BadData)?;
        require!(pause.version == 2 && pause.reserved == [0; 7], BunkerError::BadData);

        Ok(Self::Current(pause))
    }

    pub(crate) fn authority(&self) -> &Address {
        match self {
            Self::Legacy(pause) => &pause.pause_authority,
            Self::Current(pause) => &pause.pause_authority,
        }
    }

    pub(crate) fn is_active(&self) -> Result<bool> {
        let Self::Current(pause) = self else { return Ok(false) };
        let deadline = i64::from_le_bytes(pause.deadline);

        Ok(deadline != 0 && Clock::get()?.unix_timestamp < deadline)
    }
}
