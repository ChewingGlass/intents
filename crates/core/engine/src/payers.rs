//! The payers of a plan. The guards measure each payer that is no signer input as a signer input
//! under `noOtherOutflows`, with the rent cap as the rent payer's SOL allowance (`DESIGN.md` 4.5,
//! rule 5). The planner and the registry's `execute` read the payers here.

#[cfg(not(target_os = "solana"))]
use intents_spec::builder::PAYER_RENT_PLACEHOLDER;
use intents_spec::Address;

pub const SYSTEM_PROGRAM: Address = Address([0; 32]);
pub const TRANSFER: [u8; 4] = [2, 0, 0, 0];

/// The fee payer and the rent payer of the plan that holds the intent. A builder names the rent payer with a placeholder,
/// and never names the fee payer. Under CPI it writes the rent payer's address in place of the placeholder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Payers<'a> {
    pub fee: &'a Address,
    pub rent: &'a Address,
}

impl<'a> Payers<'a> {
    pub fn pays(&self, address: &Address) -> bool {
        address == self.fee || address == self.rent
    }

    /// Each payer that is no signer input, once. Rule 5 of `DESIGN.md` 4.5 gives it the guards of
    /// a signer input under `noOtherOutflows`.
    pub fn measured<'s>(&self, signer_inputs: &'s [Address]) -> impl Iterator<Item = &'a Address> + 's
    where
        'a: 's,
    {
        let rent = Some(self.rent).filter(|rent| rent != &self.fee);

        [Some(self.fee), rent].into_iter().flatten().filter(move |payer| !signer_inputs.contains(payer))
    }

    /// The rent payer for the placeholder, or the address itself for any other address.
    #[cfg(not(target_os = "solana"))]
    pub fn replace_placeholder<'b>(&self, address: &'b Address) -> &'b Address
    where
        'a: 'b,
    {
        if *address == PAYER_RENT_PLACEHOLDER {
            return self.rent;
        }

        address
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn measures_each_payer_that_is_no_signer_input_once() {
        let (fee, rent, signer) = (Address([1; 32]), Address([2; 32]), Address([3; 32]));
        let measured = |payers: Payers<'_>, inputs: &[Address]| payers.measured(inputs).copied().collect::<Vec<_>>();

        assert_eq!(measured(Payers { fee: &fee, rent: &rent }, &[signer]), [fee, rent]);
        assert_eq!(measured(Payers { fee: &fee, rent: &fee }, &[]), [fee]);
        assert_eq!(measured(Payers { fee: &fee, rent: &rent }, &[rent]), [fee]);
        assert_eq!(measured(Payers { fee: &signer, rent: &signer }, &[signer]), []);
    }

    #[test]
    fn maps_the_placeholder_to_the_rent_payer() {
        let fee = Address([1; 32]);
        let rent = Address([2; 32]);
        let payers = Payers { fee: &fee, rent: &rent };

        assert_eq!(payers.replace_placeholder(&PAYER_RENT_PLACEHOLDER), &rent);
        assert_eq!(payers.replace_placeholder(&fee), &fee);
    }
}
