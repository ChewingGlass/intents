//! The Whirlpool instruction that enforces a deposit's square-root price limits.

use crate::{Address, SpecError};

pub const WHIRLPOOL_PROGRAM: Address = Address([
    14, 3, 104, 95, 142, 144, 144, 83, 228, 88, 18, 28, 102, 245, 167, 106, 237, 199, 112, 106, 161, 28, 130, 248, 170,
    149, 42, 143, 43, 120, 121, 169,
]);
pub const INCREASE_LIQUIDITY_BY_TOKEN_AMOUNTS_V2: [u8; 8] = [239, 251, 9, 124, 210, 198, 53, 43];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepositPriceBand {
    pub min_sqrt_x64: u128,
    pub max_sqrt_x64: u128,
}

impl DepositPriceBand {
    pub fn read(data: &[u8]) -> Result<Option<Self>, SpecError> {
        let Some(args) = data.strip_prefix(&INCREASE_LIQUIDITY_BY_TOKEN_AMOUNTS_V2) else { return Ok(None) };
        let Some((&0, amounts_and_band)) = args.split_first() else { return Err(SpecError::BadCode) };
        let band = amounts_and_band.get(16..).ok_or(SpecError::Truncated)?;
        let (min, rest) = band.split_first_chunk::<16>().ok_or(SpecError::Truncated)?;
        let (max, remaining) = rest.split_first_chunk::<16>().ok_or(SpecError::Truncated)?;
        let min_sqrt_x64 = u128::from_le_bytes(*min);
        let max_sqrt_x64 = u128::from_le_bytes(*max);

        if remaining.is_empty() || min_sqrt_x64 == 0 || min_sqrt_x64 > max_sqrt_x64 {
            return Err(SpecError::BadCode);
        }

        Ok(Some(Self { min_sqrt_x64, max_sqrt_x64 }))
    }
}
