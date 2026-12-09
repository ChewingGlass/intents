use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{MessageAge, MessageWindow};

use crate::BunkerError;

pub(crate) fn window(issued_at: u64, expires_at: u64, maximum: MessageAge) -> Result<MessageWindow> {
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| BunkerError::InvalidWindow)?;

    MessageWindow::new(issued_at, expires_at, now, maximum).map_err(|_| BunkerError::InvalidWindow.into())
}
