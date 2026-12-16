use solana_address::Address;
use spr_client::UnsignedMessage;

/// What the wallet's Solana key signs to send a shielded spend.
pub struct PreparedSpend {
    pub message: UnsignedMessage,
}

/// The Privacy Rings pool program, which every spend calls.
pub fn pool_program() -> Address {
    spr_interface::pda::shielded_pool_program_id()
}

impl PreparedSpend {
    /// The message in its wire form, which the signers sign.
    pub fn message_bytes(&self) -> Vec<u8> {
        self.message.message.serialize()
    }

    pub fn last_valid_block_height(&self) -> u64 {
        self.message.last_valid_block_height
    }
}
