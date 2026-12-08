use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use sdp_intents_render::base58;
use sdp_intents_spec::builder::IndexedInstruction;
use sdp_intents_spec::verify_args::CheckedInstructions;
use sdp_intents_spec::whirlpool::{DepositPriceBand, WHIRLPOOL_PROGRAM};
use sdp_intents_spec::{Address, SpecError};

/// The price bounds of each Whirlpool deposit that a check builds. A bunker text states them after
/// the outcome.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DepositPrices(Vec<DepositPrice>);

impl DepositPrices {
    /// The bounds in the expanded check `check`, whose instructions index `accounts`.
    pub fn read(check: &[u8], accounts: &[Address]) -> Result<Self, SpecError> {
        DepositPrice::read(check, accounts).map(Self)
    }

    pub fn lines(&self) -> impl Iterator<Item = String> + '_ {
        self.0.iter().map(DepositPrice::line)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DepositPrice {
    pool: Address,
    band: DepositPriceBand,
}

impl DepositPrice {
    pub(crate) fn read(check: &[u8], accounts: &[Address]) -> Result<Vec<Self>, SpecError> {
        if !accounts.contains(&WHIRLPOOL_PROGRAM) {
            return Ok(Vec::new());
        }

        let checked = CheckedInstructions::parse(check, accounts)?;
        checked
            .instructions
            .map(|instruction| Self::from_instruction(&checked, instruction?))
            .filter_map(Result::transpose)
            .collect()
    }

    fn from_instruction(
        checked: &CheckedInstructions<'_>,
        instruction: IndexedInstruction<'_>,
    ) -> Result<Option<Self>, SpecError> {
        if checked.address(instruction.program)? != WHIRLPOOL_PROGRAM {
            return Ok(None);
        }

        let Some(band) = DepositPriceBand::read(instruction.data)? else { return Ok(None) };
        let pool = instruction.accounts.first().ok_or(SpecError::BadIndex)?.account;

        Ok(Some(Self { pool: checked.address(pool)?, band }))
    }

    pub(crate) fn line(&self) -> String {
        format!(
            "Whirlpool pool {} price bounds, sqrt(B/A) Q64.64: {} to {}",
            base58(&self.pool),
            self.band.min_sqrt_x64,
            self.band.max_sqrt_x64,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_spec::verify_args::{SegmentLayoutView, SnapshotPlace, SEGMENT_LAYOUT_LEN};
    use sdp_intents_spec::whirlpool::INCREASE_LIQUIDITY_BY_TOKEN_AMOUNTS_V2;

    fn check(place: SnapshotPlace, min: u128, max: u128) -> Vec<u8> {
        let data =
            [&INCREASE_LIQUIDITY_BY_TOKEN_AMOUNTS_V2[..], &[0; 17], &min.to_le_bytes(), &max.to_le_bytes(), &[0]]
                .concat();
        let instructions = [&[1, 0, 1][..], &u16::try_from(data.len()).unwrap().to_le_bytes(), &[1, 0], &data].concat();
        let layout = SegmentLayoutView::from_bytes(&[0; SEGMENT_LAYOUT_LEN]).with_snapshot_place(place);

        [&[0; 24][..], &layout, &[0], &u32::try_from(instructions.len()).unwrap().to_le_bytes(), &instructions].concat()
    }

    #[test]
    fn reads_the_exact_checked_bounds_with_or_without_a_snapshot_account() {
        let pool = Address([1; 32]);
        let min = 1u128.wrapping_shl(64);
        let max = 2u128.wrapping_shl(64);
        let layouts = [(SnapshotPlace::Returned, 6), (SnapshotPlace::Account, 8), (SnapshotPlace::Off, 6)];

        for (place, fixed) in layouts {
            let accounts: Vec<Address> =
                core::iter::repeat_n(Address::default(), fixed).chain([WHIRLPOOL_PROGRAM, pool]).collect();
            let bands = DepositPrice::read(&check(place, min, max), &accounts).unwrap();
            let [band] = bands.as_slice() else { panic!("expected one checked band") };
            let line = band.line();

            assert!(line.contains(&base58(&pool)));
            assert!(line.contains("18446744073709551616 to 36893488147419103232"));
            assert_ne!(bands, DepositPrice::read(&check(place, min, max.saturating_add(1)), &accounts).unwrap());
        }
    }

    #[test]
    fn an_instruction_from_another_program_has_no_whirlpool_price_band() {
        let check = check(SnapshotPlace::Returned, 1, 2);
        let accounts: Vec<Address> = core::iter::repeat_n(Address::default(), 8).chain([WHIRLPOOL_PROGRAM]).collect();

        assert!(DepositPrice::read(&check, &accounts).unwrap().is_empty());
    }
}
