//! Prices, ticks and liquidity, as `orca_whirlpools_core` 2.1.1 computes them. A price is in base
//! units of token B for one whole token A, which is how a person states it. The pool's price is
//! `sqrt_price^2 / 2^128` base units of B for one base unit of A.
//!
//! A typed price converts to the tick at or below it, then rounds outward to the pool's tick
//! spacing, so the position's range holds the whole typed range.

use core::num::NonZeroU16;

use intents_builder::Build;

use crate::refusal::{Refusal, Stop};
use crate::u256::{mul_div, U256};

pub const MIN_TICK_INDEX: i32 = -443_636;
pub const MAX_TICK_INDEX: i32 = 443_636;
pub const MIN_SQRT_PRICE_X64: u128 = 4_295_048_016;
pub const MAX_SQRT_PRICE_X64: u128 = 79_226_673_515_401_279_992_447_579_055;
const BPS: u128 = 10_000;

/// `get_sqrt_price_positive_tick`: the factor for each bit of the tick, as Q32.96.
const POSITIVE_FACTORS: [(i32, u128); 18] = [
    (2, 79_236_085_330_515_764_027_303_304_731),
    (4, 79_244_008_939_048_815_603_706_035_061),
    (8, 79_259_858_533_276_714_757_314_932_305),
    (16, 79_291_567_232_598_584_799_939_703_904),
    (32, 79_355_022_692_464_371_645_785_046_466),
    (64, 79_482_085_999_252_804_386_437_311_141),
    (128, 79_736_823_300_114_093_921_829_183_326),
    (256, 80_248_749_790_819_932_309_965_073_892),
    (512, 81_282_483_887_344_747_381_513_967_011),
    (1_024, 83_390_072_131_320_151_908_154_831_281),
    (2_048, 87_770_609_709_833_776_024_991_924_138),
    (4_096, 97_234_110_755_111_693_312_479_820_773),
    (8_192, 119_332_217_159_966_728_226_237_229_890),
    (16_384, 179_736_315_981_702_064_433_883_588_727),
    (32_768, 407_748_233_172_238_350_107_850_275_304),
    (65_536, 2_098_478_828_474_011_932_436_660_412_517),
    (131_072, 55_581_415_166_113_811_149_459_800_483_533),
    (262_144, 38_992_368_544_603_139_932_233_054_999_993_551),
];

/// `get_sqrt_price_negative_tick`: the factor for each bit of the tick's magnitude, as Q64.64.
const NEGATIVE_FACTORS: [(i32, u128); 18] = [
    (2, 18_444_899_583_751_176_498),
    (4, 18_443_055_278_223_354_162),
    (8, 18_439_367_220_385_604_838),
    (16, 18_431_993_317_065_449_817),
    (32, 18_417_254_355_718_160_513),
    (64, 18_387_811_781_193_591_352),
    (128, 18_329_067_761_203_520_168),
    (256, 18_212_142_134_806_087_854),
    (512, 17_980_523_815_641_551_639),
    (1_024, 17_526_086_738_831_147_013),
    (2_048, 16_651_378_430_235_024_244),
    (4_096, 15_030_750_278_693_429_944),
    (8_192, 12_247_334_978_882_834_399),
    (16_384, 8_131_365_268_884_726_200),
    (32_768, 3_584_323_654_723_342_297),
    (65_536, 696_457_651_847_595_233),
    (131_072, 26_294_789_957_452_057),
    (262_144, 37_481_735_321_082),
];

/// The pool price that sets the deposit's execution bounds, as the signed text prints it. The
/// planner states the pool's sqrt price, and nothing compares it with the price when the transaction
/// runs. So the builder returns the price as the `planPrice` output, rounded down, and keeps only the
/// printed price. Two stated prices that print one text then build one deposit.
pub(crate) struct DepositPriceQuote(Price);

impl DepositPriceQuote {
    pub(crate) fn record(build: &mut Build<'_>, live_sqrt_price: u128, decimals_a: u8) -> Result<Self, Stop> {
        let stated = build.stated(live_sqrt_price.to_le_bytes())?;
        let quote = Self::printing(u128::from_le_bytes(stated.to_print()), decimals_a)?;
        build.output(&quote.0.b_per_whole_a.to_le_bytes());

        Ok(quote)
    }

    /// The quote of the price that the text prints for `sqrt_price`.
    fn printing(sqrt_price: u128, decimals_a: u8) -> Result<Self, Stop> {
        let printed = Price::at(sqrt_price, decimals_a);

        if printed == 0 || printed == u64::MAX {
            return Err(Refusal::UnprintablePrice.into());
        }

        Ok(Self(Price { b_per_whole_a: printed, decimals_a }))
    }

    pub(crate) fn at_tick(&self, tick_current: i32) -> Option<PoolPrice> {
        Some(PoolPrice { sqrt_price: self.0.scaled_sqrt_price(BPS)?.floor, tick_current })
    }

    /// The sqrt prices at which the deposit still lands: `slippage_bps` of the printed price either
    /// side of it, rounded toward it, within the program's bounds.
    pub(crate) fn bounds(&self, slippage_bps: u16) -> Option<SqrtPriceBounds> {
        let bps = u128::from(slippage_bps);
        let min = self.0.scaled_sqrt_price(BPS.checked_sub(bps)?)?.ceil;
        let max = self.0.scaled_sqrt_price(BPS.checked_add(bps)?)?.floor;
        let clamped = |sqrt_price: u128| sqrt_price.clamp(MIN_SQRT_PRICE_X64, MAX_SQRT_PRICE_X64);

        Some(SqrtPriceBounds { min: clamped(min), max: clamped(max) })
    }
}

/// A sqrt price that is not an integer, between the integers below and above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RoundedSqrtPrice {
    floor: u128,
    ceil: u128,
}

/// The sqrt price of `tick`, as Q64.64, or `None` outside the tick range.
pub fn sqrt_price_at_tick(tick: i32) -> Option<u128> {
    if !(MIN_TICK_INDEX..=MAX_TICK_INDEX).contains(&tick) {
        return None;
    }

    match tick >= 0 {
        true => {
            let first = match tick & 1 {
                0 => 79_228_162_514_264_337_593_543_950_336,
                _ => 79_232_123_823_359_799_118_286_999_567,
            };
            let ratio = POSITIVE_FACTORS
                .iter()
                .filter(|(bit, _)| tick & bit != 0)
                .try_fold(first, |ratio, (_, factor)| U256::product(ratio, *factor).shr(96).to_u128())?;

            Some(ratio.wrapping_shr(32))
        }
        false => {
            let magnitude = tick.checked_neg()?;
            let first = match magnitude & 1 {
                0 => 18_446_744_073_709_551_616,
                _ => 18_445_821_805_675_392_311,
            };

            NEGATIVE_FACTORS
                .iter()
                .filter(|(bit, _)| magnitude & bit != 0)
                .try_fold(first, |ratio: u128, (_, factor)| Some(ratio.checked_mul(*factor)?.wrapping_shr(64)))
        }
    }
}

/// A price in base units of token B for one whole token A, which has `decimals_a` decimals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Price {
    pub b_per_whole_a: u64,
    pub decimals_a: u8,
}

impl Price {
    /// How the price at `sqrt_price` compares with this price.
    fn compare(self, sqrt_price: u128) -> core::cmp::Ordering {
        let scaled = 10_u128
            .checked_pow(u32::from(self.decimals_a))
            .and_then(|scale| U256::product(sqrt_price, sqrt_price).checked_mul(scale));
        let typed = U256::new(u128::from(self.b_per_whole_a), 0);

        match scaled {
            Some(scaled) => scaled.cmp(&typed),
            None => core::cmp::Ordering::Greater,
        }
    }

    /// The sqrt price, as Q64.64, of `factor_bps / 10_000` times this price. The root of the price as
    /// Q128.128 is `floor` or `ceil` shifted left by the halvings that fit the price in a `u128`.
    fn scaled_sqrt_price(self, factor_bps: u128) -> Option<RoundedSqrtPrice> {
        let scale = 10_u128.checked_pow(u32::from(self.decimals_a))?.checked_mul(BPS)?;
        let numerator = u128::from(self.b_per_whole_a).checked_mul(factor_bps)?;
        let per_base_unit = U256::new(numerator, 0).div_rem(U256::from_u128(scale))?.quotient;

        let halvings = per_base_unit.bits().saturating_sub(128).div_ceil(2);
        let root = isqrt(per_base_unit.shr(halvings.checked_mul(2)?).to_u128()?);

        Some(RoundedSqrtPrice { floor: root.checked_shl(halvings)?, ceil: root.checked_add(1)?.checked_shl(halvings)? })
    }

    /// The price of `sqrt_price` in base units of B for one whole A, rounded down. A price above
    /// `u64::MAX` reads as `u64::MAX`.
    pub fn at(sqrt_price: u128, decimals_a: u8) -> u64 {
        let scaled = 10_u128
            .checked_pow(u32::from(decimals_a))
            .and_then(|scale| U256::product(sqrt_price, sqrt_price).checked_mul(scale));

        scaled.and_then(|scaled| u64::try_from(scaled.hi()).ok()).unwrap_or(u64::MAX)
    }
}

/// The highest tick whose price is at or below `price`, or `None` when the lowest tick is above it.
pub fn tick_at_or_below(price: Price) -> Option<i32> {
    let below = |tick: i32| sqrt_price_at_tick(tick).is_some_and(|sqrt| price.compare(sqrt).is_le());

    if !below(MIN_TICK_INDEX) {
        return None;
    }

    let (mut low, mut high) = (MIN_TICK_INDEX, MAX_TICK_INDEX);

    while low < high {
        let middle = low.checked_add(high.checked_sub(low)?.checked_add(1)?.checked_div(2)?)?;

        match below(middle) {
            true => low = middle,
            false => high = middle.checked_sub(1)?,
        }
    }

    Some(low)
}

/// The lowest tick whose price is at or above `price`, or `None` when the highest tick is below it.
pub fn tick_at_or_above(price: Price) -> Option<i32> {
    let above = |tick: i32| sqrt_price_at_tick(tick).is_some_and(|sqrt| price.compare(sqrt).is_ge());

    if !above(MAX_TICK_INDEX) {
        return None;
    }

    let (mut low, mut high) = (MIN_TICK_INDEX, MAX_TICK_INDEX);

    while low < high {
        let middle = low.checked_add(high.checked_sub(low)?.checked_div(2)?)?;

        match above(middle) {
            true => high = middle,
            false => low = middle.checked_add(1)?,
        }
    }

    Some(low)
}

/// The ticks of a position, on the pool's tick spacing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickRange {
    pub lower: i32,
    pub upper: i32,
}

/// Why typed prices give no range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeError {
    Inverted,
    OutsideTicks,
    Empty,
}

/// The range that holds the typed prices: the lower price rounds down to the spacing, and the upper
/// price rounds up.
pub fn range_for_prices(lower: Price, upper: Price, spacing: NonZeroU16) -> Result<TickRange, RangeError> {
    if lower.b_per_whole_a >= upper.b_per_whole_a {
        return Err(RangeError::Inverted);
    }

    let spacing = i32::from(spacing.get());
    let lowest = ceil_to(MIN_TICK_INDEX, spacing).ok_or(RangeError::OutsideTicks)?;
    let highest = floor_to(MAX_TICK_INDEX, spacing).ok_or(RangeError::OutsideTicks)?;

    let lower_tick = tick_at_or_below(lower).and_then(|tick| floor_to(tick, spacing));
    let upper_tick = tick_at_or_above(upper).and_then(|tick| ceil_to(tick, spacing));
    let (Some(lower), Some(upper)) = (lower_tick, upper_tick) else {
        return Err(RangeError::OutsideTicks);
    };

    if lower < lowest || upper > highest {
        return Err(RangeError::OutsideTicks);
    }

    if lower >= upper {
        return Err(RangeError::Empty);
    }

    Ok(TickRange { lower, upper })
}

fn floor_to(tick: i32, spacing: i32) -> Option<i32> {
    tick.checked_div_euclid(spacing)?.checked_mul(spacing)
}

fn ceil_to(tick: i32, spacing: i32) -> Option<i32> {
    floor_to(tick.checked_neg()?, spacing)?.checked_neg()
}

/// The token amounts of `liquidity` between two sqrt prices, as `try_get_amount_delta_a` and `_b`.
pub fn amount_a(lower: u128, upper: u128, liquidity: u128, round_up: bool) -> Option<u64> {
    let numerator = U256::product(liquidity, upper.checked_sub(lower)?).checked_shl(64)?;
    let divided = numerator.div_rem(U256::product(lower, upper))?;
    let quotient = divided.quotient.to_u64()?;

    match round_up && !divided.remainder.is_zero() {
        true => quotient.checked_add(1),
        false => Some(quotient),
    }
}

pub fn amount_b(lower: u128, upper: u128, liquidity: u128, round_up: bool) -> Option<u64> {
    let product = U256::product(liquidity, upper.checked_sub(lower)?);
    let quotient = product.shr(64).to_u64()?;
    let exact = product.shr(64).checked_shl(64) == Some(product);

    match round_up && !exact {
        true => quotient.checked_add(1),
        false => Some(quotient),
    }
}

/// What a position's liquidity holds at the pool's price.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Amounts {
    pub a: u64,
    pub b: u64,
}

/// Where the pool's price stands against a range, by the pool's current tick, as the Whirlpool
/// program decides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Below,
    Inside,
    Above,
}

pub fn standing(tick_current: i32, range: TickRange) -> Standing {
    match (tick_current < range.lower, tick_current < range.upper) {
        (true, _) => Standing::Below,
        (false, true) => Standing::Inside,
        (false, false) => Standing::Above,
    }
}

/// The pool's state that prices a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolPrice {
    pub sqrt_price: u128,
    pub tick_current: i32,
}

/// The amounts of `liquidity` in `range` at `pool`, rounded down as a withdrawal rounds them.
pub fn amounts_for_liquidity(pool: PoolPrice, range: TickRange, liquidity: u128) -> Option<Amounts> {
    let lower = sqrt_price_at_tick(range.lower)?;
    let upper = sqrt_price_at_tick(range.upper)?;

    match standing(pool.tick_current, range) {
        Standing::Below => Some(Amounts { a: amount_a(lower, upper, liquidity, false)?, b: 0 }),
        Standing::Inside => Some(Amounts {
            a: amount_a(pool.sqrt_price, upper, liquidity, false)?,
            b: amount_b(lower, pool.sqrt_price, liquidity, false)?,
        }),
        Standing::Above => Some(Amounts { a: 0, b: amount_b(lower, upper, liquidity, false)? }),
    }
}

/// The most liquidity that `max` amounts buy in `range` at `pool`, as the Whirlpool program's
/// `ByTokenAmounts` method computes it before it rounds the amounts up.
pub fn liquidity_for_amounts(pool: PoolPrice, range: TickRange, max: Amounts) -> Option<u128> {
    let lower = sqrt_price_at_tick(range.lower)?;
    let upper = sqrt_price_at_tick(range.upper)?;
    let from_a = |low: u128| liquidity_from_a(max.a, low, upper);
    let from_b = |high: u128| liquidity_from_b(max.b, lower, high);

    match standing(pool.tick_current, range) {
        Standing::Below => from_a(lower),
        Standing::Inside => Some(from_a(pool.sqrt_price)?.min(from_b(pool.sqrt_price)?)),
        Standing::Above => from_b(upper),
    }
}

fn liquidity_from_a(amount: u64, lower: u128, upper: u128) -> Option<u128> {
    let numerator = U256::product(lower, upper).checked_mul(u128::from(amount))?;
    let denominator = U256::from_u128(upper.checked_sub(lower)?).checked_shl(64)?;

    numerator.div_rem(denominator)?.quotient.to_u128()
}

fn liquidity_from_b(amount: u64, lower: u128, upper: u128) -> Option<u128> {
    mul_div(u128::from(amount), 1_u128.wrapping_shl(64), upper.checked_sub(lower)?, false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SqrtPriceBounds {
    pub min: u128,
    pub max: u128,
}

/// The integer square root, rounded down.
fn isqrt(value: u128) -> u128 {
    if value < 2 {
        return value;
    }

    let bits = 128_u32.saturating_sub(value.leading_zeros());
    let mut root = 1_u128.wrapping_shl(bits.div_ceil(2));

    loop {
        let next = value.checked_div(root).unwrap_or(0).saturating_add(root).wrapping_shr(1);

        if next >= root {
            return root;
        }

        root = next;
    }
}

/// `amount` less `bps` of it, rounded down.
pub fn less_bps(amount: u64, bps: u16) -> Option<u64> {
    let kept = BPS.checked_sub(u128::from(bps))?;

    u64::try_from(mul_div(u128::from(amount), kept, BPS, false)?).ok()
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::format;

    use super::*;

    fn spacing(value: u16) -> NonZeroU16 {
        NonZeroU16::new(value).unwrap()
    }

    #[test]
    fn sqrt_prices_match_the_core_crate() {
        assert_eq!(sqrt_price_at_tick(0), Some(18_446_744_073_709_551_616));
        assert_eq!(sqrt_price_at_tick(MIN_TICK_INDEX), Some(MIN_SQRT_PRICE_X64));
        assert_eq!(sqrt_price_at_tick(MAX_TICK_INDEX), Some(MAX_SQRT_PRICE_X64));
        assert_eq!(sqrt_price_at_tick(1), Some(18_447_666_387_855_959_850));
        assert_eq!(sqrt_price_at_tick(-1), Some(18_445_821_805_675_392_311));
        assert_eq!(sqrt_price_at_tick(MAX_TICK_INDEX + 1), None);
    }

    /// The devnet SOL/devUSDC pool: SOL has 9 decimals, and 22.46 devUSDC buys one SOL at tick -37963.
    #[test]
    fn a_typed_price_finds_the_tick_that_holds_it() {
        let price = Price { b_per_whole_a: 22_460_000, decimals_a: 9 };

        let below = tick_at_or_below(price).unwrap();

        assert_eq!(below, -37_963);
        assert!(Price::at(sqrt_price_at_tick(below).unwrap(), 9) <= 22_460_000);
        assert!(Price::at(sqrt_price_at_tick(below + 1).unwrap(), 9) > 22_460_000);
        assert_eq!(tick_at_or_above(price), Some(below + 1));
    }

    #[test]
    fn a_range_rounds_outward_to_the_spacing() {
        let lower = Price { b_per_whole_a: 20_000_000, decimals_a: 9 };
        let upper = Price { b_per_whole_a: 25_000_000, decimals_a: 9 };

        let range = range_for_prices(lower, upper, spacing(64)).unwrap();

        assert_eq!(range.lower % 64, 0);
        assert_eq!(range.upper % 64, 0);
        assert!(Price::at(sqrt_price_at_tick(range.lower).unwrap(), 9) <= 20_000_000);
        assert!(Price::at(sqrt_price_at_tick(range.upper).unwrap(), 9) >= 25_000_000);
    }

    #[test]
    fn bad_ranges_are_named() {
        let price = |b_per_whole_a| Price { b_per_whole_a, decimals_a: 9 };

        assert_eq!(range_for_prices(price(25), price(20), spacing(64)), Err(RangeError::Inverted));
        assert_eq!(range_for_prices(price(25), price(25), spacing(64)), Err(RangeError::Inverted));
        assert_eq!(range_for_prices(price(0), price(20), spacing(64)), Err(RangeError::OutsideTicks));
    }

    #[test]
    fn liquidity_for_amounts_round_trips_to_at_most_the_amounts() {
        let range = TickRange { lower: -38_400, upper: -37_504 };
        let pool = PoolPrice { sqrt_price: 2_764_594_492_613_740_036, tick_current: -37_962 };
        let max = Amounts { a: 10_000_000, b: 300_000 };

        let liquidity = liquidity_for_amounts(pool, range, max).unwrap();
        let held = amounts_for_liquidity(pool, range, liquidity).unwrap();

        assert!(liquidity > 0);
        assert!(held.a <= max.a && held.b <= max.b);
        assert!(held.a >= max.a - 2 || held.b >= max.b - 2, "one amount binds");
    }

    #[test]
    fn slippage_bounds_hold_the_price() {
        let sqrt_price = 2_764_594_492_613_740_036_u128;
        let quote = DepositPriceQuote::printing(sqrt_price, 9).unwrap();

        let bounds = quote.bounds(100).unwrap();

        assert!(bounds.min < sqrt_price && sqrt_price < bounds.max);
        assert!(quote.bounds(10_001).is_none());
    }

    proptest::proptest! {
        /// Whirlpool's bounds lie inside the band that the text prints: `slippage_bps` of the
        /// printed price either side of it.
        #[test]
        fn the_bounds_lie_inside_the_printed_band(
            sqrt_price in MIN_SQRT_PRICE_X64..MAX_SQRT_PRICE_X64,
            decimals_a in 0u8..13,
            slippage_bps in 0u16..10_000,
        ) {
            let Ok(quote) = DepositPriceQuote::printing(sqrt_price, decimals_a) else { return Ok(()) };
            let bounds = quote.bounds(slippage_bps).unwrap();
            let bps = u128::from(slippage_bps);

            proptest::prop_assert!(share_bps(quote.0, bounds.min) >= BPS.checked_sub(bps).unwrap());
            proptest::prop_assert!(
                share_bps(quote.0, bounds.max) <= BPS.checked_add(bps).unwrap() || bounds.max == MAX_SQRT_PRICE_X64
            );
        }
    }

    /// The price at `sqrt_price` as a share of `printed`, in basis points, rounded down.
    fn share_bps(printed: Price, sqrt_price: u128) -> u128 {
        let scale = 10_u128.pow(u32::from(printed.decimals_a)).checked_mul(BPS).unwrap();
        let squared = U256::product(sqrt_price, sqrt_price).checked_mul(scale).unwrap();

        squared.div_rem(U256::new(u128::from(printed.b_per_whole_a), 0)).unwrap().quotient.to_u128().unwrap()
    }

    /// The sqrt price of `hundredths / 100` base units of B for one whole A, which has 6 decimals.
    fn sqrt_of(hundredths: u128) -> u128 {
        u128::MAX.div_euclid(100_000_000).saturating_mul(hundredths).isqrt()
    }

    fn quote(sqrt_price: u128) -> DepositPriceQuote {
        DepositPriceQuote::printing(sqrt_price, 6).unwrap()
    }

    /// The text prints the plan price rounded down to one base unit of B. A stated price of 4.01
    /// and one of 4.99 print the same text, so they must give the same deposit.
    #[test]
    fn two_stated_prices_with_one_text_give_the_same_bounds() {
        let [low, high] = [sqrt_of(401), sqrt_of(499)];
        assert_eq!([Price::at(low, 6), Price::at(high, 6)], [4, 4]);

        assert_eq!(quote(low).bounds(100), quote(high).bounds(100));
    }

    #[test]
    fn isqrt_rounds_down() {
        assert_eq!(isqrt(0), 0);
        assert_eq!(isqrt(15), 3);
        assert_eq!(isqrt(16), 4);
        assert_eq!(isqrt(u128::MAX), u64::MAX.into());
    }
}
