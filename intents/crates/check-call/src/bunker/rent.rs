/// The bytes before the exemption threshold in the Rent sysvar's data.
const RENT_THRESHOLD: core::ops::Range<usize> = 8..16;

/// The rent-exempt balance of an account of `len` bytes, as the runtime prices it with a threshold
/// of 2 years or, after SIMD-0194, of 1. Another threshold is refused, because only these two have
/// an exact integer price.
pub fn rent_exempt(rent_sysvar: &[u8], len: usize) -> Option<u64> {
    let lamports_per_byte = u64::from_le_bytes(*rent_sysvar.first_chunk::<8>()?);
    let threshold = f64::from_le_bytes(*rent_sysvar.get(RENT_THRESHOLD)?.first_chunk::<8>()?).to_bits();
    let years = [(1.0f64, 1), (2.0f64, 2)].into_iter().find(|(known, _)| known.to_bits() == threshold)?.1;

    u64::try_from(len).ok()?.checked_add(128)?.checked_mul(lamports_per_byte)?.checked_mul(years)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rent_sysvar(lamports_per_byte_year: u64, threshold: f64) -> Vec<u8> {
        [&lamports_per_byte_year.to_le_bytes()[..], &threshold.to_le_bytes(), &[50]].concat()
    }

    #[test]
    fn the_rent_is_two_years_of_the_accounts_bytes() {
        assert_eq!(rent_exempt(&rent_sysvar(3_480, 2.0), 340), Some(3_257_280));
        assert_eq!(rent_exempt(&rent_sysvar(6_960, 1.0), 340), Some(3_257_280));
        assert_eq!(rent_exempt(&rent_sysvar(3_480, 1.5), 340), None);
        assert_eq!(rent_exempt(&[0; 8], 340), None);
    }
}
