//! The PDA that runs an intent, and the rules that its program states for the check's payers and
//! labels (`DESIGN.md`, 4.7). [`crate::InnerIntent::as_pda`] applies both before any call, so no
//! program can run an intent without them. It takes only the PDA's address, so a program can
//! check the intent and its text before it holds the seeds that sign. The seeds come with
//! [`crate::BegunIntent::steps`].

use intents_spec::registry::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use pinocchio::Address;

use crate::{InnerError, REGISTRY};

/// A PDA of `program` and the seeds that sign for it. The address derives from the seeds, so the
/// payer rule and the signature always name the same account.
pub struct PdaSigner<'a> {
    pda: Pda<'a>,
    seeds: &'a [&'a [u8]],
}

impl<'a> PdaSigner<'a> {
    /// `seeds` end with the bump.
    pub fn new(seeds: &'a [&'a [u8]], program: &'a Address) -> Result<Self, InnerError> {
        let address = Address::create_program_address(seeds, program).map_err(|_| InnerError::WrongAccount)?;

        Ok(Self { pda: Pda { address, program }, seeds })
    }

    pub fn address(&self) -> &Address {
        &self.pda.address
    }

    pub fn pda(&self) -> Pda<'a> {
        self.pda
    }

    pub(crate) fn seeds(&self) -> &[&[u8]] {
        self.seeds
    }
}

/// The PDA of `program` that runs an intent, without its seeds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pda<'a> {
    address: Address,
    program: &'a Address,
}

impl<'a> Pda<'a> {
    pub fn new(address: Address, program: &'a Address) -> Self {
        Self { address, program }
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub(crate) fn program(&self) -> &Address {
        self.program
    }

    pub(crate) fn check_payers(&self, payers: [&Address; 2], rent: RentPolicy) -> Result<(), InnerError> {
        let [fee_payer, rent_payer] = payers;
        let forbidden_rent = rent == RentPolicy::ExternalOnly && rent_payer == &self.address;

        match fee_payer == &self.address || forbidden_rent {
            true => Err(InnerError::PdaPays),
            false => Ok(()),
        }
    }

    /// The PDA's own book of labels: the registry's list of the empty name.
    fn own_book(&self) -> Address {
        let seeds: [&[u8]; 3] = [LABELS_SEED, self.address.as_ref(), &OWN_BOOK_NAME_HASH];

        Address::find_program_address(&seeds, &REGISTRY).0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RentPolicy {
    ExternalOnly,
    /// The wallet must bind its rent allowance to the owner's signed text.
    SignedByOwner,
}

/// Which book's labels a text that the registry renders for the PDA may print. Another party's
/// book could label a worthless mint `USDC`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignedTextPolicy {
    /// The PDA's own book, or none. Only a PDA whose book nobody else can write may use it.
    PdaBook,
    /// No book.
    NoLabels,
}

impl SignedTextPolicy {
    pub(crate) fn refuse_foreign_book(self, book: Option<&[u8; 32]>, pda: &Pda<'_>) -> Result<(), InnerError> {
        let allowed = match (self, book) {
            (_, None) => true,
            (SignedTextPolicy::PdaBook, Some(book)) => *book == pda.own_book().to_bytes(),
            (SignedTextPolicy::NoLabels, Some(_)) => false,
        };

        match allowed {
            true => Ok(()),
            false => Err(InnerError::WrongBook),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owner_signed_rent_policy_allows_the_pda_to_pay_rent() {
        let program = Address::new_from_array([4; 32]);
        let (_, bump) = Address::find_program_address(&[b"wallet"], &program);
        let bump = [bump];
        let seeds: [&[u8]; 2] = [b"wallet", &bump];
        let signer = PdaSigner::new(&seeds, &program).unwrap().pda();
        let external = Address::new_from_array([8; 32]);
        let own = signer.address();

        assert_eq!(signer.check_payers([&external, own], RentPolicy::ExternalOnly), Err(InnerError::PdaPays));
        assert_eq!(signer.check_payers([&external, own], RentPolicy::SignedByOwner), Ok(()));
        assert_eq!(signer.check_payers([own, &external], RentPolicy::SignedByOwner), Err(InnerError::PdaPays));
    }
}
