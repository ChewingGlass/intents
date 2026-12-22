//! A Whirlpool position and the ticks at its range ends, in the layouts of `orca_whirlpools_client`
//! 8.0.0. The position mint's holder owns the position. The fees that a position owes since its last
//! checkpoint come from the fee growth inside its range, as `collect_fees_quote` computes them.

use bytemuck::{Pod, Zeroable};
use intents_builder::account::{data, is_uninitialized, ProgramAccount};
use pinocchio::account::AccountView;
use pinocchio::address::Address;

use crate::price::TickRange;
use crate::u256::U256;
use crate::whirlpool::WhirlpoolHeadV1;
use crate::WHIRLPOOL_PROGRAM;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct PositionV1 {
    pub discriminator: [u8; 8],
    pub whirlpool: [u8; 32],
    pub position_mint: [u8; 32],
    pub liquidity: [u8; 16],
    pub tick_lower_index: [u8; 4],
    pub tick_upper_index: [u8; 4],
    pub fee_growth_checkpoint_a: [u8; 16],
    pub fee_owed_a: [u8; 8],
    pub fee_growth_checkpoint_b: [u8; 16],
    pub fee_owed_b: [u8; 8],
    pub reward_infos: [PositionRewardV1; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct PositionRewardV1 {
    pub growth_inside_checkpoint: [u8; 16],
    pub amount_owed: [u8; 8],
}

const _: () = assert!(core::mem::size_of::<PositionV1>() == 216);
const _: () = assert!(core::mem::align_of::<PositionV1>() == 1);
const _: () = assert!(core::mem::offset_of!(PositionV1, whirlpool) == 8);
const _: () = assert!(core::mem::offset_of!(PositionV1, position_mint) == 40);
const _: () = assert!(core::mem::offset_of!(PositionV1, liquidity) == 72);
const _: () = assert!(core::mem::offset_of!(PositionV1, tick_lower_index) == 88);
const _: () = assert!(core::mem::offset_of!(PositionV1, fee_owed_a) == 112);
const _: () = assert!(core::mem::offset_of!(PositionV1, fee_owed_b) == 136);
const _: () = assert!(core::mem::offset_of!(PositionV1, reward_infos) == 144);

impl ProgramAccount for PositionV1 {
    const OWNER: Address = WHIRLPOOL_PROGRAM;
    /// `sha256("account:Position")[..8]`.
    const DISCRIMINATOR: &'static [u8] = &[170, 188, 143, 228, 122, 64, 247, 208];
}

impl PositionV1 {
    pub fn whirlpool(&self) -> Address {
        Address::new_from_array(self.whirlpool)
    }

    pub fn position_mint(&self) -> Address {
        Address::new_from_array(self.position_mint)
    }

    pub fn liquidity(&self) -> u128 {
        u128::from_le_bytes(self.liquidity)
    }

    pub fn range(&self) -> TickRange {
        TickRange { lower: i32::from_le_bytes(self.tick_lower_index), upper: i32::from_le_bytes(self.tick_upper_index) }
    }

    /// The reward amount that the position owes at `index`, as of its last update.
    pub fn reward_owed(&self, index: usize) -> u64 {
        self.reward_infos.get(index).map_or(0, |reward| u64::from_le_bytes(reward.amount_owed))
    }

    /// Whether `close_position` accepts the position: no liquidity, no fees owed, and no rewards owed.
    pub fn is_empty(&self) -> bool {
        self.liquidity() == 0
            && u64::from_le_bytes(self.fee_owed_a) == 0
            && u64::from_le_bytes(self.fee_owed_b) == 0
            && self.reward_infos.iter().all(|reward| u64::from_le_bytes(reward.amount_owed) == 0)
    }
}

/// The fee growth outside a tick, by token. A tick that holds no liquidity reads as zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeeGrowth {
    pub a: u128,
    pub b: u128,
}

const TICKS_PER_ARRAY: i32 = 88;
/// `sha256("account:TickArray")[..8]`, the fixed tick array.
const FIXED_TICK_ARRAY: [u8; 8] = [69, 97, 189, 190, 110, 7, 66, 187];
/// `sha256("account:DynamicTickArray")[..8]`.
const DYNAMIC_TICK_ARRAY: [u8; 8] = [17, 216, 246, 142, 225, 199, 218, 56];
/// A fixed array's ticks start after the discriminator and the start index. Each tick is its
/// `initialized` byte and 112 bytes of data.
const FIXED_TICKS: usize = 12;
const FIXED_TICK_LEN: usize = 113;
/// A dynamic array's ticks start after the start index, the pool and the `u128` bitmap. Each tick is
/// a borsh enum: one byte for an empty tick, and 113 for a tick that holds data.
const DYNAMIC_BITMAP: usize = 44;
const DYNAMIC_TICKS: usize = 60;
const TICK_DATA_LEN: usize = 112;
/// The fee growths outside, inside a tick's data: after `liquidity_net` and `liquidity_gross`.
const FEE_GROWTH_A: usize = 32;
const FEE_GROWTH_B: usize = 48;

/// A tick array of either layout. Each layout has its own discriminator, which [`fee_growth_outside`] reads.
struct TickArray;

impl ProgramAccount for TickArray {
    const OWNER: Address = WHIRLPOOL_PROGRAM;
    const DISCRIMINATOR: &'static [u8] = &[];
}

/// Why a tick array cannot give a tick's fee growth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotATickArray;

/// The fee growth outside `tick` from the tick array that holds it, of either layout. An array that
/// nobody created holds no liquidity, so its ticks read as zero.
pub fn fee_growth_outside(array: &AccountView, tick: i32, spacing: u16) -> Result<FeeGrowth, NotATickArray> {
    if is_uninitialized(array) {
        return Ok(FeeGrowth::default());
    }

    let data = data::<TickArray>(array).ok_or(NotATickArray)?;
    let start = data.get(8..12).and_then(|bytes| bytes.first_chunk::<4>()).map(|bytes| i32::from_le_bytes(*bytes));
    let index = start.and_then(|start| tick_index_in_array(tick, start, spacing)).ok_or(NotATickArray)?;

    let tick_data = match data.first_chunk::<8>() {
        Some(&FIXED_TICK_ARRAY) => fixed_tick(&data, index),
        Some(&DYNAMIC_TICK_ARRAY) => dynamic_tick(&data, index),
        Some(_) | None => return Err(NotATickArray),
    };

    tick_data.map_or(Ok(FeeGrowth::default()), |tick_data| {
        Ok(FeeGrowth { a: read_u128(tick_data, FEE_GROWTH_A)?, b: read_u128(tick_data, FEE_GROWTH_B)? })
    })
}

fn tick_index_in_array(tick: i32, start: i32, spacing: u16) -> Option<usize> {
    let offset = tick.checked_sub(start)?;
    let index = offset.checked_div(i32::from(spacing))?;

    match offset.checked_rem(i32::from(spacing)) == Some(0) && (0..TICKS_PER_ARRAY).contains(&index) {
        true => usize::try_from(index).ok(),
        false => None,
    }
}

/// The 112 bytes of tick `index`, or `None` for a tick that holds no data.
fn fixed_tick(data: &[u8], index: usize) -> Option<&[u8]> {
    let start = index.checked_mul(FIXED_TICK_LEN)?.checked_add(FIXED_TICKS)?;
    let tick = data.get(start..start.checked_add(FIXED_TICK_LEN)?)?;
    let (initialized, rest) = tick.split_first()?;

    (*initialized == 1).then_some(rest)
}

/// The bitmap names the ticks that hold data, so the ticks before `index` that hold data each add
/// their data length to its offset.
fn dynamic_tick(data: &[u8], index: usize) -> Option<&[u8]> {
    let bitmap = u128::from_le_bytes(*data.get(DYNAMIC_BITMAP..DYNAMIC_TICKS)?.first_chunk::<16>()?);
    let bit = 1_u128.checked_shl(u32::try_from(index).ok()?)?;

    if bitmap & bit == 0 {
        return None;
    }

    let filled_before = usize::try_from((bitmap & bit.wrapping_sub(1)).count_ones()).ok()?;
    let start = DYNAMIC_TICKS.checked_add(index)?.checked_add(filled_before.checked_mul(TICK_DATA_LEN)?)?;
    let tick = data.get(start..start.checked_add(1)?.checked_add(TICK_DATA_LEN)?)?;
    let (tag, rest) = tick.split_first()?;

    (*tag == 1).then_some(rest)
}

fn read_u128(data: &[u8], offset: usize) -> Result<u128, NotATickArray> {
    let bytes = data.get(offset..).and_then(|bytes| bytes.first_chunk::<16>()).ok_or(NotATickArray)?;

    Ok(u128::from_le_bytes(*bytes))
}

/// The fees that `position` owes now, in base units of A and B: those at its checkpoint, and the
/// growth inside its range since then.
pub fn fees_owed(
    pool: &WhirlpoolHeadV1,
    position: &PositionV1,
    lower: FeeGrowth,
    upper: FeeGrowth,
) -> Option<OwedFees> {
    let range = position.range();
    let tick = pool.tick_current_index();
    let global = FeeGrowth { a: pool.fee_growth_global_a(), b: pool.fee_growth_global_b() };
    let below = match tick < range.lower {
        true => FeeGrowth { a: global.a.wrapping_sub(lower.a), b: global.b.wrapping_sub(lower.b) },
        false => lower,
    };
    let above = match tick >= range.upper {
        true => FeeGrowth { a: global.a.wrapping_sub(upper.a), b: global.b.wrapping_sub(upper.b) },
        false => upper,
    };
    let inside_a = global.a.wrapping_sub(below.a).wrapping_sub(above.a);
    let inside_b = global.b.wrapping_sub(below.b).wrapping_sub(above.b);

    let owed = |inside: u128, checkpoint: [u8; 16], owed: [u8; 8]| -> Option<u64> {
        let delta = inside.wrapping_sub(u128::from_le_bytes(checkpoint));
        let accrued = U256::product(delta, position.liquidity()).shr(64).to_u64()?;

        u64::from_le_bytes(owed).checked_add(accrued)
    };

    Some(OwedFees {
        a: owed(inside_a, position.fee_growth_checkpoint_a, position.fee_owed_a)?,
        b: owed(inside_b, position.fee_growth_checkpoint_b, position.fee_owed_b)?,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwedFees {
    pub a: u64,
    pub b: u64,
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn the_discriminators_are_anchors_account_discriminators() {
        let hash = |name: &str| solana_sha256_hasher::hash(name.as_bytes()).to_bytes();

        assert_eq!(&hash("account:Position")[..8], PositionV1::DISCRIMINATOR);
        assert_eq!(hash("account:TickArray")[..8], FIXED_TICK_ARRAY);
        assert_eq!(hash("account:DynamicTickArray")[..8], DYNAMIC_TICK_ARRAY);
    }

    #[test]
    fn a_tick_off_the_spacing_or_outside_the_array_has_no_index() {
        assert_eq!(tick_index_in_array(128, 0, 64), Some(2));
        assert_eq!(tick_index_in_array(100, 0, 64), None);
        assert_eq!(tick_index_in_array(-64, 0, 64), None);
        assert_eq!(tick_index_in_array(88 * 64, 0, 64), None);
    }

    #[test]
    fn a_dynamic_tick_skips_the_data_of_earlier_filled_ticks() {
        let mut data = vec![0_u8; DYNAMIC_TICKS + 3 + 2 * TICK_DATA_LEN];
        data[DYNAMIC_BITMAP] = 0b101;
        data[DYNAMIC_TICKS] = 1;
        let third = DYNAMIC_TICKS + 1 + TICK_DATA_LEN + 1;
        data[third] = 1;
        data[third + 1 + FEE_GROWTH_A] = 9;

        let tick = dynamic_tick(&data, 2).unwrap();

        assert_eq!(read_u128(tick, FEE_GROWTH_A), Ok(9));
        assert_eq!(dynamic_tick(&data, 1), None);
    }
}
