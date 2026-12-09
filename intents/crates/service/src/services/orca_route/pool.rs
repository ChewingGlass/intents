//! The Whirlpool accounts that a swap price reads, from their bytes at the offsets of Whirlpool
//! 0.4 (`orca_whirlpools_client` 8.0.0). Each offset counts the 8-byte discriminator.

use core::num::NonZeroU16;

use orca_whirlpools_core::{
    AdaptiveFeeConstantsFacade, AdaptiveFeeVariablesFacade, OracleFacade, TickArrayFacade, TickFacade, WhirlpoolFacade,
    TICK_ARRAY_SIZE,
};
use sdp_intents_planner::Account;
use sdp_intents_spec::whirlpool::WHIRLPOOL_PROGRAM;
use sdp_intents_spec::Address;

/// `sha256("account:Whirlpool")[..8]`.
pub(super) const WHIRLPOOL_DISCRIMINATOR: [u8; 8] = [63, 149, 209, 12, 225, 128, 99, 9];
/// `sha256("account:TickArray")[..8]`.
const FIXED_TICK_ARRAY_DISCRIMINATOR: [u8; 8] = [69, 97, 189, 190, 110, 7, 66, 187];
/// `sha256("account:DynamicTickArray")[..8]`.
const DYNAMIC_TICK_ARRAY_DISCRIMINATOR: [u8; 8] = [17, 216, 246, 142, 225, 199, 218, 56];
/// `sha256("account:Oracle")[..8]`.
const ORACLE_DISCRIMINATOR: [u8; 8] = [139, 194, 131, 179, 140, 179, 229, 244];

pub(super) const WHIRLPOOL_LEN: u64 = 653;
const TICK_SPACING: usize = 41;
const FEE_TIER_INDEX_SEED: usize = 43;
const FEE_RATE: usize = 45;
const PROTOCOL_FEE_RATE: usize = 47;
const LIQUIDITY: usize = 49;
const SQRT_PRICE: usize = 65;
const TICK_CURRENT_INDEX: usize = 81;
pub(super) const TOKEN_MINT_A: usize = 101;
const FEE_GROWTH_GLOBAL_A: usize = 165;
pub(super) const TOKEN_MINT_B: usize = 181;
const FEE_GROWTH_GLOBAL_B: usize = 245;

const ARRAY_START_TICK_INDEX: usize = 8;
const FIXED_TICKS: usize = 12;
const FIXED_TICK_LEN: usize = 113;
const DYNAMIC_TICKS: usize = 60;
/// A tick's data after its `initialized` flag or its dynamic tag: `liquidity_net`,
/// `liquidity_gross`, two fee growths, and three reward growths.
const TICK_DATA_LEN: usize = 112;

const ORACLE_TRADE_ENABLE_TIMESTAMP: usize = 40;
const ORACLE_CONSTANTS: usize = 48;
/// The constants hold 18 bytes of values and 16 reserved bytes.
const ORACLE_VARIABLES: usize = 82;

/// `SysvarC1ock11111111111111111111111111111111`.
pub(super) const CLOCK_SYSVAR: Address = Address([
    6, 167, 213, 23, 24, 199, 116, 201, 40, 86, 99, 152, 105, 29, 94, 182, 139, 94, 184, 163, 155, 75, 109, 92, 115,
    85, 91, 33, 0, 0, 0, 0,
]);
const CLOCK_UNIX_TIMESTAMP: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    AToB,
    BToA,
}

/// A Whirlpool and the state that its swap math reads. The reward fields stay at their defaults,
/// because a swap does not read them.
#[derive(Clone, Debug)]
pub(super) struct Pool {
    pub address: Address,
    pub mint_a: Address,
    pub mint_b: Address,
    pub tick_spacing: NonZeroU16,
    pub state: WhirlpoolFacade,
}

impl Pool {
    pub fn parse(address: Address, account: &Account) -> Option<Self> {
        let data = whirlpool_data(account, &WHIRLPOOL_DISCRIMINATOR)?;
        let state = WhirlpoolFacade {
            fee_tier_index_seed: bytes(data, FEE_TIER_INDEX_SEED)?,
            tick_spacing: u16::from_le_bytes(bytes(data, TICK_SPACING)?),
            fee_rate: u16::from_le_bytes(bytes(data, FEE_RATE)?),
            protocol_fee_rate: u16::from_le_bytes(bytes(data, PROTOCOL_FEE_RATE)?),
            liquidity: u128::from_le_bytes(bytes(data, LIQUIDITY)?),
            sqrt_price: u128::from_le_bytes(bytes(data, SQRT_PRICE)?),
            tick_current_index: i32::from_le_bytes(bytes(data, TICK_CURRENT_INDEX)?),
            fee_growth_global_a: u128::from_le_bytes(bytes(data, FEE_GROWTH_GLOBAL_A)?),
            fee_growth_global_b: u128::from_le_bytes(bytes(data, FEE_GROWTH_GLOBAL_B)?),
            ..WhirlpoolFacade::default()
        };

        Some(Self {
            address,
            mint_a: Address(bytes(data, TOKEN_MINT_A)?),
            mint_b: Address(bytes(data, TOKEN_MINT_B)?),
            tick_spacing: NonZeroU16::new(state.tick_spacing)?,
            state,
        })
    }

    /// The direction of a swap of `sell` for `buy`, when they are the pool's two mints.
    pub fn direction(&self, sell: &Address, buy: &Address) -> Option<Direction> {
        match (*sell == self.mint_a && *buy == self.mint_b, *sell == self.mint_b && *buy == self.mint_a) {
            (true, false) => Some(Direction::AToB),
            (false, true) => Some(Direction::BToA),
            (true, true) | (false, false) => None,
        }
    }

    /// An adaptive fee pool's swap reads its oracle.
    pub fn has_adaptive_fee(&self) -> bool {
        self.state.is_initialized_with_adaptive_fee()
    }
}

/// The tick array at `start`. An account that nobody created reads as zeros, as the Whirlpool
/// program reads it.
pub(super) fn tick_array(start: i32, account: Option<&Account>) -> Option<TickArrayFacade> {
    let Some(account) = account else {
        return Some(TickArrayFacade { start_tick_index: start, ticks: [TickFacade::default(); TICK_ARRAY_SIZE] });
    };

    let ticks = match whirlpool_data(account, &FIXED_TICK_ARRAY_DISCRIMINATOR) {
        Some(data) => fixed_ticks(data)?,
        None => dynamic_ticks(whirlpool_data(account, &DYNAMIC_TICK_ARRAY_DISCRIMINATOR)?)?,
    };
    let stored_start = i32::from_le_bytes(bytes(&account.data, ARRAY_START_TICK_INDEX)?);

    (stored_start == start).then_some(TickArrayFacade { start_tick_index: start, ticks })
}

fn fixed_ticks(data: &[u8]) -> Option<[TickFacade; TICK_ARRAY_SIZE]> {
    let (ticks, _) = data.get(FIXED_TICKS..)?.as_chunks::<FIXED_TICK_LEN>();
    let ticks: Vec<TickFacade> = ticks
        .iter()
        .take(TICK_ARRAY_SIZE)
        .map(|tick| {
            let (flag, rest) = tick.split_first()?;

            match flag {
                0 => Some(TickFacade::default()),
                1 => initialized_tick(rest),
                _ => None,
            }
        })
        .collect::<Option<_>>()?;

    ticks.try_into().ok()
}

/// Each dynamic tick is a tag, then the tick's data when the tag is 1.
fn dynamic_ticks(data: &[u8]) -> Option<[TickFacade; TICK_ARRAY_SIZE]> {
    let mut rest = data.get(DYNAMIC_TICKS..)?;
    let mut ticks = [TickFacade::default(); TICK_ARRAY_SIZE];

    for tick in &mut ticks {
        let (tag, after) = rest.split_first()?;

        rest = match tag {
            0 => after,
            1 => {
                *tick = initialized_tick(after)?;
                after.get(TICK_DATA_LEN..)?
            }
            _ => return None,
        };
    }

    Some(ticks)
}

fn initialized_tick(data: &[u8]) -> Option<TickFacade> {
    let reward = |index: usize| bytes(data, 64usize.checked_add(index.checked_mul(16)?)?).map(u128::from_le_bytes);

    Some(TickFacade {
        initialized: true,
        liquidity_net: i128::from_le_bytes(bytes(data, 0)?),
        liquidity_gross: u128::from_le_bytes(bytes(data, 16)?),
        fee_growth_outside_a: u128::from_le_bytes(bytes(data, 32)?),
        fee_growth_outside_b: u128::from_le_bytes(bytes(data, 48)?),
        reward_growths_outside: [reward(0)?, reward(1)?, reward(2)?],
    })
}

pub(super) fn oracle(account: &Account) -> Option<OracleFacade> {
    let data = whirlpool_data(account, &ORACLE_DISCRIMINATOR)?;
    let at = |base: usize, offset: usize| base.checked_add(offset);
    let constants = AdaptiveFeeConstantsFacade {
        filter_period: u16::from_le_bytes(bytes(data, ORACLE_CONSTANTS)?),
        decay_period: u16::from_le_bytes(bytes(data, at(ORACLE_CONSTANTS, 2)?)?),
        reduction_factor: u16::from_le_bytes(bytes(data, at(ORACLE_CONSTANTS, 4)?)?),
        adaptive_fee_control_factor: u32::from_le_bytes(bytes(data, at(ORACLE_CONSTANTS, 6)?)?),
        max_volatility_accumulator: u32::from_le_bytes(bytes(data, at(ORACLE_CONSTANTS, 10)?)?),
        tick_group_size: u16::from_le_bytes(bytes(data, at(ORACLE_CONSTANTS, 14)?)?),
        major_swap_threshold_ticks: u16::from_le_bytes(bytes(data, at(ORACLE_CONSTANTS, 16)?)?),
    };
    let variables = AdaptiveFeeVariablesFacade {
        last_reference_update_timestamp: u64::from_le_bytes(bytes(data, ORACLE_VARIABLES)?),
        last_major_swap_timestamp: u64::from_le_bytes(bytes(data, at(ORACLE_VARIABLES, 8)?)?),
        volatility_reference: u32::from_le_bytes(bytes(data, at(ORACLE_VARIABLES, 16)?)?),
        tick_group_index_reference: i32::from_le_bytes(bytes(data, at(ORACLE_VARIABLES, 20)?)?),
        volatility_accumulator: u32::from_le_bytes(bytes(data, at(ORACLE_VARIABLES, 24)?)?),
    };

    Some(OracleFacade {
        trade_enable_timestamp: u64::from_le_bytes(bytes(data, ORACLE_TRADE_ENABLE_TIMESTAMP)?),
        adaptive_fee_constants: constants,
        adaptive_fee_variables: variables,
    })
}

/// The Clock sysvar's `unix_timestamp`, which an adaptive fee reads.
pub(super) fn clock_timestamp(account: &Account) -> Option<u64> {
    u64::try_from(i64::from_le_bytes(bytes(&account.data, CLOCK_UNIX_TIMESTAMP)?)).ok()
}

/// The data of an account that the Whirlpool program owns and that starts with `discriminator`.
fn whirlpool_data<'a>(account: &'a Account, discriminator: &[u8; 8]) -> Option<&'a [u8]> {
    (account.owner == WHIRLPOOL_PROGRAM && account.data.starts_with(discriminator)).then_some(account.data.as_slice())
}

fn bytes<const N: usize>(data: &[u8], offset: usize) -> Option<[u8; N]> {
    data.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    #[test]
    fn each_discriminator_is_anchors_account_discriminator() {
        let discriminator = |name: &str| Sha256::digest(format!("account:{name}"))[..8].to_vec();

        assert_eq!(discriminator("Whirlpool"), WHIRLPOOL_DISCRIMINATOR);
        assert_eq!(discriminator("TickArray"), FIXED_TICK_ARRAY_DISCRIMINATOR);
        assert_eq!(discriminator("DynamicTickArray"), DYNAMIC_TICK_ARRAY_DISCRIMINATOR);
        assert_eq!(discriminator("Oracle"), ORACLE_DISCRIMINATOR);
    }

    #[test]
    fn the_clock_is_the_clock_sysvar() {
        assert_eq!(bs58::encode(CLOCK_SYSVAR.0).into_string(), "SysvarC1ock11111111111111111111111111111111");
    }

    #[test]
    fn a_fixed_tick_array_is_its_ticks_and_the_pool() {
        assert_eq!(FIXED_TICK_LEN, 1 + TICK_DATA_LEN);
        assert_eq!(FIXED_TICKS + TICK_ARRAY_SIZE * FIXED_TICK_LEN + 32, 9_988);
    }

    #[test]
    fn a_dynamic_tick_array_reads_initialized_ticks_only() {
        let mut data = DYNAMIC_TICK_ARRAY_DISCRIMINATOR.to_vec();
        data.extend_from_slice(&(-88i32).to_le_bytes());
        data.resize(DYNAMIC_TICKS, 0);
        data.push(1);
        data.extend_from_slice(&(-5i128).to_le_bytes());
        data.extend_from_slice(&5u128.to_le_bytes());
        data.resize(data.len() + TICK_DATA_LEN - 32, 0);
        data.extend(core::iter::repeat_n(0, TICK_ARRAY_SIZE - 1));
        let account = Account { owner: WHIRLPOOL_PROGRAM, lamports: 1, data };

        let array = tick_array(-88, Some(&account)).unwrap();

        assert_eq!(array.ticks[0].liquidity_net, -5);
        assert!(array.ticks[0].initialized);
        assert!(array.ticks[1..].iter().all(|tick| !tick.initialized));
        assert_eq!(tick_array(0, Some(&account)), None, "an array at another start");
    }

    #[test]
    fn an_account_of_another_owner_is_no_tick_array() {
        let mut data = FIXED_TICK_ARRAY_DISCRIMINATOR.to_vec();
        data.resize(9_988, 0);

        assert_eq!(tick_array(0, Some(&Account { owner: Address([1; 32]), lamports: 1, data })), None);
    }
}
