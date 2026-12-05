//! The rent-exempt minimum of an account, from the cluster's Rent sysvar. It matches
//! `Rent::try_minimum_balance` of `solana-rent` 4.5: the data and a fixed overhead, at the rate,
//! doubled while the exemption threshold is the old 2.0. SIMD-0194 sets the threshold to 1.0.

use sdp_intents_spec::Address;

use crate::EngineError;

/// Solana's rent sysvar, `SysvarRent111111111111111111111111111111111`.
pub const RENT_SYSVAR: Address = Address([
    6, 167, 213, 23, 25, 44, 92, 81, 33, 140, 201, 76, 61, 74, 241, 127, 88, 218, 238, 8, 155, 161, 253, 68, 227, 219,
    217, 138, 0, 0, 0, 0,
]);
/// Each account pays rent for 128 bytes more than it holds.
const ACCOUNT_STORAGE_OVERHEAD: u64 = 128;
/// The Rent sysvar's `exemption_threshold` as `f64::to_le_bytes`: 2.0, and 1.0 after SIMD-0194.
const THRESHOLD_TWO: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 64];
const THRESHOLD_ONE: [u8; 8] = [0, 0, 0, 0, 0, 0, 240, 63];

/// The cluster's rent: lamports for each byte-year, and the years that make an account exempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rent {
    lamports_per_byte_year: u64,
    exemption_years: u64,
}

impl Rent {
    /// The rent of every cluster before SIMD-0194, the highest that a cluster charges. A simulation
    /// funds an account with it when it does not read the sysvar.
    pub const HIGHEST: Self = Self { lamports_per_byte_year: 3_480, exemption_years: 2 };

    /// Reads the sysvar's data. Another threshold than 2.0 or 1.0 is refused, because the rule
    /// for it is unknown.
    pub fn from_sysvar(data: &[u8]) -> Result<Self, EngineError> {
        let [rate, threshold] = [0usize, 8].map(|start| data.get(start..start.saturating_add(8)));
        let rate: [u8; 8] = rate.and_then(|bytes| bytes.try_into().ok()).ok_or(EngineError::Compute)?;
        let exemption_years = match threshold.and_then(|bytes| <[u8; 8]>::try_from(bytes).ok()) {
            Some(THRESHOLD_TWO) => 2,
            Some(THRESHOLD_ONE) => 1,
            _ => return Err(EngineError::Compute),
        };

        Ok(Self { lamports_per_byte_year: u64::from_le_bytes(rate), exemption_years })
    }

    /// The lamports that make an account of `len` bytes rent-exempt, or `None` on overflow.
    pub fn exempt_minimum(&self, len: u64) -> Option<u64> {
        len.checked_add(ACCOUNT_STORAGE_OVERHEAD)?
            .checked_mul(self.lamports_per_byte_year)?
            .checked_mul(self.exemption_years)
    }
}

/// The rent-exempt minimum of an account of `len` bytes, by the Rent sysvar's data `sysvar`.
pub fn rent_exempt_minimum(sysvar: &[u8], len: u64) -> Result<u64, EngineError> {
    Rent::from_sysvar(sysvar)?.exempt_minimum(len).ok_or(EngineError::Compute)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sysvar(rate: u64, threshold: f64) -> Vec<u8> {
        [&rate.to_le_bytes()[..], &threshold.to_le_bytes(), &[50]].concat()
    }

    /// A token account of 165 bytes takes 2,039,280 lamports on mainnet today.
    #[test]
    fn reads_the_rate_and_the_threshold_of_the_sysvar() {
        assert_eq!(rent_exempt_minimum(&sysvar(3_480, 2.0), 165), Ok(2_039_280));
        assert_eq!(rent_exempt_minimum(&sysvar(6_960, 1.0), 165), Ok(2_039_280));
        assert_eq!(Rent::HIGHEST.exempt_minimum(165), Some(2_039_280));
        assert_eq!(rent_exempt_minimum(&sysvar(3_480, 1.5), 165), Err(EngineError::Compute));
        assert_eq!(rent_exempt_minimum(&[0; 8], 165), Err(EngineError::Compute));
    }
}
