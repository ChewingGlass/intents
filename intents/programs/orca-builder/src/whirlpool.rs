//! A Whirlpool pool account, in the layout of `orca_whirlpools_client` 8.0.0. Most builders read only
//! its head. A collect also reads the reward state after `fee_growth_global_b`.

use bytemuck::{Pod, Zeroable};
use pinocchio::address::Address;
use sdp_intents_builder::account::ProgramAccount;

use crate::WHIRLPOOL_PROGRAM;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct WhirlpoolHeadV1 {
    pub discriminator: [u8; 8],
    pub whirlpools_config: [u8; 32],
    pub whirlpool_bump: [u8; 1],
    pub tick_spacing: [u8; 2],
    pub fee_tier_index_seed: [u8; 2],
    pub fee_rate: [u8; 2],
    pub protocol_fee_rate: [u8; 2],
    pub liquidity: [u8; 16],
    pub sqrt_price: [u8; 16],
    pub tick_current_index: [u8; 4],
    pub protocol_fee_owed_a: [u8; 8],
    pub protocol_fee_owed_b: [u8; 8],
    pub token_mint_a: [u8; 32],
    pub token_vault_a: [u8; 32],
    pub fee_growth_global_a: [u8; 16],
    pub token_mint_b: [u8; 32],
    pub token_vault_b: [u8; 32],
    pub fee_growth_global_b: [u8; 16],
}

const _: () = assert!(core::mem::size_of::<WhirlpoolHeadV1>() == 261);
const _: () = assert!(core::mem::align_of::<WhirlpoolHeadV1>() == 1);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, tick_spacing) == 41);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, tick_current_index) == 81);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, sqrt_price) == 65);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, token_mint_a) == 101);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, token_vault_a) == 133);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, token_mint_b) == 181);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, fee_growth_global_a) == 165);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, token_vault_b) == 213);
const _: () = assert!(core::mem::offset_of!(WhirlpoolHeadV1, fee_growth_global_b) == 245);

/// One reward of a pool. A reward with no mint is not initialized.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct WhirlpoolRewardV1 {
    pub mint: [u8; 32],
    pub vault: [u8; 32],
    pub extension: [u8; 32],
    pub emissions_per_second_x64: [u8; 16],
    pub growth_global_x64: [u8; 16],
}

/// The whole pool account: the head, then the reward state.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct WhirlpoolV1 {
    pub head: WhirlpoolHeadV1,
    pub reward_last_updated_timestamp: [u8; 8],
    pub reward_infos: [WhirlpoolRewardV1; REWARDS],
}

pub const REWARDS: usize = 3;

const _: () = assert!(core::mem::size_of::<WhirlpoolRewardV1>() == 128);
const _: () = assert!(core::mem::offset_of!(WhirlpoolRewardV1, emissions_per_second_x64) == 96);
const _: () = assert!(core::mem::size_of::<WhirlpoolV1>() == 653);
const _: () = assert!(core::mem::align_of::<WhirlpoolV1>() == 1);
const _: () = assert!(core::mem::offset_of!(WhirlpoolV1, reward_infos) == 269);

impl ProgramAccount for WhirlpoolV1 {
    const OWNER: Address = WHIRLPOOL_PROGRAM;
    const DISCRIMINATOR: [u8; 8] = WhirlpoolHeadV1::DISCRIMINATOR;
}

impl WhirlpoolRewardV1 {
    pub fn mint(&self) -> Address {
        Address::new_from_array(self.mint)
    }

    pub fn vault(&self) -> Address {
        Address::new_from_array(self.vault)
    }

    pub fn initialized(&self) -> bool {
        self.mint != [0; 32]
    }

    pub fn emits(&self) -> bool {
        self.emissions_per_second_x64 != [0; 16]
    }
}

impl ProgramAccount for WhirlpoolHeadV1 {
    const OWNER: Address = WHIRLPOOL_PROGRAM;
    /// `sha256("account:Whirlpool")[..8]`.
    const DISCRIMINATOR: [u8; 8] = [63, 149, 209, 12, 225, 128, 99, 9];
}

/// The side of the pool that a swap pays in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    AToB,
    BToA,
}

impl WhirlpoolHeadV1 {
    pub fn tick_spacing(&self) -> u16 {
        u16::from_le_bytes(self.tick_spacing)
    }

    pub fn tick_current_index(&self) -> i32 {
        i32::from_le_bytes(self.tick_current_index)
    }

    pub fn sqrt_price(&self) -> u128 {
        u128::from_le_bytes(self.sqrt_price)
    }

    pub fn fee_growth_global_a(&self) -> u128 {
        u128::from_le_bytes(self.fee_growth_global_a)
    }

    pub fn fee_growth_global_b(&self) -> u128 {
        u128::from_le_bytes(self.fee_growth_global_b)
    }

    pub fn mint_a(&self) -> Address {
        Address::new_from_array(self.token_mint_a)
    }

    pub fn mint_b(&self) -> Address {
        Address::new_from_array(self.token_mint_b)
    }

    pub fn vault_a(&self) -> Address {
        Address::new_from_array(self.token_vault_a)
    }

    pub fn vault_b(&self) -> Address {
        Address::new_from_array(self.token_vault_b)
    }

    /// `None` unless the input and the output are the pool's two mints.
    pub fn direction(&self, input: &Address, output: &Address) -> Option<Direction> {
        let (a, b) = (self.mint_a(), self.mint_b());

        match (*input == a && *output == b, *input == b && *output == a) {
            (true, _) => Some(Direction::AToB),
            (_, true) => Some(Direction::BToA),
            (false, false) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_discriminator_is_anchors_account_discriminator() {
        let hash = solana_sha256_hasher::hash(b"account:Whirlpool").to_bytes();

        assert_eq!(hash[..8], WhirlpoolHeadV1::DISCRIMINATOR);
    }
}
