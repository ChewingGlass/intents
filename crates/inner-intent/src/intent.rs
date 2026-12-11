use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use pinocchio::account::Ref;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer};
use pinocchio::error::ProgramError;
use pinocchio::instruction::{InstructionAccount, InstructionView};
use pinocchio::{AccountView, Address, ProgramResult};
use sdp_intents_spec::builder::{IndexedInstruction, IndexedInstructions, IndexedMetaV1};
use sdp_intents_spec::labels::Labels;
use sdp_intents_spec::scratch::IntentScratch;
use sdp_intents_spec::verify_args::INNER_FIXED_ACCOUNTS;
use sdp_intents_spec::{Address as SpecAddress, END_INTENT};

use crate::check_data::CheckData;
use crate::fresh::FreshAccount;
use crate::steps::{Step, Steps};
use crate::{discriminator, InnerError, Pda, PdaSigner, RentPolicy, SignedTextPolicy, REGISTRY};

/// The check's fee payer, which funds the scratch account, and the scratch account, which the
/// System program follows.
const FEE_PAYER: usize = 0;
const SCRATCH: usize = 6;

/// An intent that a PDA may run once the registry checks it.
pub struct InnerIntent<'a> {
    accounts: &'a [AccountView],
    check: &'a [u8],
    data: CheckData<'a>,
    pda: Pda<'a>,
}

/// An intent that `begin_inner_intent` checked. Only [`BegunIntent::run`] consumes it, and
/// [`BegunIntent::text`] reads the text from the scratch account that the same call passed.
#[must_use = "a begun intent does nothing until it runs"]
pub struct BegunIntent<'a> {
    intent: InnerIntent<'a>,
}

/// Whether the registry may match a witness to an intent output that nothing checks when it runs.
/// `CheckedOnly` refuses one, such as a Squads transaction with no stored checks. The program picks
/// it from its own state, never from the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputPolicy {
    AnyWitness,
    CheckedOnly,
}

impl OutputPolicy {
    /// The borsh byte of the registry's `UncheckedOutputs`.
    fn byte(self) -> u8 {
        match self {
            Self::AnyWitness => 0,
            Self::CheckedOnly => 1,
        }
    }
}

pub struct PdaRentAllowance {
    pub payer: Address,
    pub max_lamports: u64,
}

impl<'a> InnerIntent<'a> {
    /// The caller selects the payer and label policies. Request data cannot waive these checks.
    pub fn as_pda(
        accounts: &'a [AccountView],
        check: &'a [u8],
        pda: Pda<'a>,
        policy: SignedTextPolicy,
        rent: RentPolicy,
    ) -> Result<Self, InnerError> {
        let [fee_payer, rent_payer, ..] = accounts else { return Err(InnerError::WrongAccount) };
        pda.check_payers([fee_payer.address(), rent_payer.address()], rent)?;

        if check.get(..8) != Some(&discriminator(b"global:begin_inner_intent")[..]) {
            return Err(InnerError::WrongCheck);
        }

        let data = CheckData::read(check)?;
        policy.refuse_foreign_book(data.book.as_ref(), &pda)?;

        if rent_payer.address() == pda.address() {
            let options = sdp_intents_spec::Intent::parse(data.intent)
                .and_then(|intent| intent.options())
                .map_err(|_| InnerError::BadData)?;

            if !options.assertions {
                return Err(InnerError::RentWithoutAssertions);
            }
        }

        Ok(Self { accounts, check, data, pda })
    }

    pub fn rent_allowance(&self) -> Option<PdaRentAllowance> {
        let rent_payer = self.accounts.get(1)?;

        (rent_payer.address() == self.pda.address())
            .then_some(PdaRentAllowance { payer: *self.pda.address(), max_lamports: self.data.rent_cap_lamports })
    }

    /// The label that a hinted entry of the PDA's own book gives the PDA. The registry prints it in
    /// place of the PDA's address, so the program's own lines can name the PDA the same way.
    pub fn signer_label(&self) -> Result<Option<String>, InnerError> {
        let Some(book) = self.data.book else { return Ok(None) };
        let Some(account) = self.accounts.iter().find(|account| account.address().to_bytes() == book) else {
            return Ok(None);
        };

        if !account.owned_by(&REGISTRY) {
            return Ok(None);
        }

        let data = account.try_borrow().map_err(|_| InnerError::BadData)?;
        let labels = Labels::parse(&data).map_err(|_| InnerError::BadData)?;
        let signer = SpecAddress(self.pda.address().to_bytes());

        Ok(labels.hinted_label(self.data.hints, &signer).map(ToOwned::to_owned))
    }

    /// The program that runs the intent.
    pub(crate) fn program(&self) -> &Address {
        self.pda.program()
    }

    /// The check's expiry, which a signed text names.
    pub fn expires_at(&self) -> u64 {
        self.data.expires_at
    }

    /// Calls `begin_inner_intent` with the check's data and `outputs`. The registry writes the
    /// guards and the intent's part of the text to the scratch account, which it creates.
    pub fn begin(self, outputs: OutputPolicy) -> Result<BegunIntent<'a>, ProgramError> {
        let data = [self.check, &[outputs.byte()]].concat();
        self.call_registry(&data)?;

        Ok(BegunIntent { intent: self })
    }

    fn call_registry(&self, data: &[u8]) -> ProgramResult {
        let metas: Vec<InstructionAccount<'_>> = (0..)
            .zip(self.accounts)
            .map(|(at, view)| {
                let writes = (at == FEE_PAYER || at == SCRATCH) && view.is_writable();

                InstructionAccount::new(view.address(), writes, view.is_signer())
            })
            .collect();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data };

        invoke_signed_with_slice(&instruction, self.accounts, &[])
    }

    /// An earlier instruction can fund or assign a fresh signer.
    fn check_signers(&self, instructions: IndexedInstructions<'_>, indexed: &[AccountView]) -> ProgramResult {
        for instruction in instructions {
            let instruction = instruction.map_err(|_| InnerError::BadData)?;

            for meta in instruction.accounts {
                let role = meta.role().map_err(|_| InnerError::BadData)?;
                let view = indexed.get(usize::from(meta.account)).ok_or(InnerError::WrongAccount)?;

                if role.signer() && view.address() != self.pda.address() && FreshAccount::of(view).is_none() {
                    return Err(InnerError::SignerNotNew.into());
                }
            }
        }

        Ok(())
    }

    /// Runs an instruction of another program as the PDA. [`crate::Steps`] hands a call of the
    /// program that runs the intent back to that program.
    pub(crate) fn invoke(
        &self,
        signer: &PdaSigner<'_>,
        instruction: &IndexedInstruction<'_>,
        indexed: &[AccountView],
    ) -> ProgramResult {
        let view = |index: u8| indexed.get(usize::from(index)).ok_or(InnerError::WrongAccount);
        let program = view(instruction.program)?.address();

        if program == self.pda.program() {
            return Err(InnerError::CallsCaller.into());
        }

        let views =
            instruction.accounts.iter().map(|meta| view(meta.account).copied()).collect::<Result<Vec<_>, _>>()?;
        let metas = instruction
            .accounts
            .iter()
            .zip(&views)
            .map(|(meta, view)| cpi_meta(meta, view.address()))
            .collect::<Result<Vec<_>, _>>()?;
        let cpi = InstructionView { program_id: program, accounts: &metas, data: instruction.data };

        if metas.iter().any(|meta| meta.is_signer && meta.address == self.pda.address()) {
            let seeds: Vec<Seed<'_>> = signer.seeds().iter().map(|seed| Seed::from(*seed)).collect();

            return invoke_signed_with_slice(&cpi, &views, &[Signer::from(seeds.as_slice())]);
        }

        invoke_signed_with_slice(&cpi, &views, &[])
    }
}

fn cpi_meta<'a>(meta: &IndexedMetaV1, address: &'a Address) -> Result<InstructionAccount<'a>, InnerError> {
    let role = meta.role().map_err(|_| InnerError::BadData)?;

    Ok(InstructionAccount::new(address, role.writable(), role.signer()))
}

impl<'a> BegunIntent<'a> {
    /// The intent's part of the text, as the registry rendered it into the scratch account that
    /// [`InnerIntent::begin`] passed. The begin call created that account, so the registry wrote
    /// every byte. The borrow holds `self`, so it ends before [`Self::run`].
    pub fn text(&self) -> Result<Ref<'_, [u8]>, InnerError> {
        let scratch = self.intent.accounts.get(SCRATCH).ok_or(InnerError::WrongAccount)?;

        if !scratch.owned_by(&REGISTRY) {
            return Err(InnerError::NoText);
        }

        let data = scratch.try_borrow().map_err(|_| InnerError::NoText)?;

        Ref::try_map(data, |data| IntentScratch::parse(data).map(|scratch| scratch.text))
            .map_err(|_| InnerError::NoText)
    }

    /// Runs the checked instructions as the PDA, then `end_intent`, which evaluates the guards that
    /// the begin call wrote and closes the scratch account. It refuses every call of the program
    /// that runs the intent.
    pub fn run(self, signer: PdaSigner<'a>) -> ProgramResult {
        let mut steps = self.steps(signer, &[])?;

        match steps.advance()? {
            Step::Ended(_) => Ok(()),
            Step::Own(_) => Err(InnerError::CallsCaller.into()),
        }
    }

    /// The checked instructions as steps, signed by `signer`, which must be the PDA of
    /// [`InnerIntent::as_pda`]. A call of the program that runs the intent is a step only when its
    /// data starts with one of `own_calls`, so that program runs it itself.
    pub fn steps(self, signer: PdaSigner<'a>, own_calls: &'a [[u8; 8]]) -> Result<Steps<'a>, ProgramError> {
        if signer.pda() != self.intent.pda {
            return Err(InnerError::WrongAccount.into());
        }

        let indexed = self.intent.accounts.get(INNER_FIXED_ACCOUNTS..).ok_or(InnerError::WrongAccount)?;
        let instructions =
            IndexedInstructions::parse(self.intent.data.instructions).map_err(|_| InnerError::BadData)?;
        self.intent.check_signers(instructions, indexed)?;

        Ok(Steps::new(self.intent, signer, indexed, instructions, own_calls))
    }
}

impl InnerIntent<'_> {
    /// `end_intent` with the fee payer, the scratch account, and the other guarded accounts.
    pub(crate) fn end(&self, indexed: &[AccountView]) -> ProgramResult {
        let guarded = indexed.get(self.data.guarded_range()?).ok_or(InnerError::WrongAccount)?;
        let payer = self.accounts.get(FEE_PAYER).ok_or(InnerError::WrongAccount)?;
        let scratch = self.accounts.get(SCRATCH).ok_or(InnerError::WrongAccount)?;
        let guarded = guarded.iter().filter(|view| view.address() != payer.address()).copied();
        let views: Vec<AccountView> = [*payer, *scratch].into_iter().chain(guarded).collect();
        let metas: Vec<InstructionAccount<'_>> =
            (0..).zip(&views).map(|(at, view)| InstructionAccount::new(view.address(), at < 2, false)).collect();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data: &END_INTENT };

        invoke_signed_with_slice(&instruction, &views, &[])
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_spec::AccountRole;

    use super::*;

    #[test]
    fn cpi_metas_keep_declared_roles_for_repeated_addresses() -> Result<(), InnerError> {
        let pda = Address::new_from_array([1; 32]);
        let fresh = Address::new_from_array([2; 32]);
        let roles = [
            (AccountRole::Readonly, false, false),
            (AccountRole::ReadonlySigner, false, true),
            (AccountRole::Writable, true, false),
            (AccountRole::WritableSigner, true, true),
        ];

        for address in [&pda, &fresh] {
            for (role, writable, signer) in roles {
                let meta = cpi_meta(&IndexedMetaV1 { account: 0, role: role.into() }, address)?;
                assert_eq!(meta.address, address);
                assert_eq!(meta.is_writable, writable);
                assert_eq!(meta.is_signer, signer);
            }
        }

        Ok(())
    }
}
