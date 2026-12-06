use alloc::vec::Vec;

use pinocchio::cpi::{get_return_data, invoke_signed_with_slice, Seed, Signer};
use pinocchio::error::ProgramError;
use pinocchio::instruction::{InstructionAccount, InstructionView};
use pinocchio::{AccountView, Address, ProgramResult};
use sdp_intents_spec::builder::{IndexedInstruction, IndexedInstructions};
use sdp_intents_spec::ASSERT_INTENT;

use crate::check_data::CheckData;
use crate::{discriminator, InnerError, PdaSigner, RentPolicy, SignedTextPolicy, REGISTRY};

/// The check's fee payer, rent payer, two indexes, two versions, guard snapshot, and System program.
const CHECK_FIXED_ACCOUNTS: usize = 8;
/// The check's fee payer, which funds the guard snapshot, and the snapshot.
const FEE_PAYER: usize = 0;
const SNAPSHOT: usize = 6;

/// An intent that a PDA may run once the registry checks it.
pub struct InnerIntent<'a> {
    accounts: &'a [AccountView],
    check: &'a [u8],
    data: CheckData<'a>,
    signer: PdaSigner<'a>,
}

/// An intent that the registry checked, which only [`CheckedIntent::run`] consumes.
#[must_use = "a checked intent does nothing until it runs"]
pub struct CheckedIntent<'a>(InnerIntent<'a>);

/// The intent's part of the message, as `check_intent_message` renders it.
pub struct CheckedText<'a> {
    pub intent: CheckedIntent<'a>,
    pub text: Vec<u8>,
}

/// The SHA-256 of the intent's part of the message, as `check_intent_digest` returns it.
pub struct CheckedDigest<'a> {
    pub intent: CheckedIntent<'a>,
    pub digest: [u8; 32],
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
        signer: PdaSigner<'a>,
        policy: SignedTextPolicy,
        rent: RentPolicy,
    ) -> Result<Self, InnerError> {
        let [fee_payer, rent_payer, ..] = accounts else { return Err(InnerError::WrongAccount) };
        signer.check_payers([fee_payer.address(), rent_payer.address()], rent)?;

        let data = CheckData::read(check)?;
        policy.refuse_foreign_book(data.book.as_ref(), &signer)?;

        if rent_payer.address() == signer.address() {
            let options = sdp_intents_spec::Intent::parse(data.intent)
                .and_then(|intent| intent.options())
                .map_err(|_| InnerError::BadData)?;

            if !options.assertions {
                return Err(InnerError::RentWithoutAssertions);
            }
        }

        Ok(Self { accounts, check, data, signer })
    }

    pub fn rent_allowance(&self) -> Option<PdaRentAllowance> {
        let rent_payer = self.accounts.get(1)?;

        (rent_payer.address() == self.signer.address())
            .then_some(PdaRentAllowance { payer: *self.signer.address(), max_lamports: self.data.rent_cap_lamports })
    }

    /// The check's expiry, which a signed text names.
    pub fn expires_at(&self) -> u64 {
        self.data.expires_at
    }

    /// Calls `check_intent` with the check's data.
    pub fn check(self) -> Result<CheckedIntent<'a>, ProgramError> {
        self.call_named_check(b"global:check_intent")?;

        Ok(CheckedIntent(self))
    }

    /// Calls `check_intent_message` with the check's data, and returns the intent's part of the
    /// message that the registry rendered.
    pub fn checked_text(self) -> Result<CheckedText<'a>, ProgramError> {
        self.call_named_check(b"global:check_intent_message")?;
        let text = registry_return()?.to_vec();

        Ok(CheckedText { intent: CheckedIntent(self), text })
    }

    /// Calls `check_intent_digest` with the check's data, and returns the SHA-256 of the intent's
    /// part of the message that the registry rendered, as [`Self::checked_text`] renders it.
    pub fn checked_digest(self) -> Result<CheckedDigest<'a>, ProgramError> {
        self.call_named_check(b"global:check_intent_digest")?;
        let digest = registry_return()?.try_into().map_err(|_| InnerError::NoText)?;

        Ok(CheckedDigest { intent: CheckedIntent(self), digest })
    }

    pub fn authorized(
        self,
        owner: &Address,
        signature: &[u8; 64],
        suffix: &[u8],
    ) -> Result<CheckedIntent<'a>, ProgramError> {
        if self.check.get(..8) != Some(&discriminator(b"global:check_intent_digest")[..]) {
            return Err(InnerError::WrongCheck.into());
        }

        if suffix.len() > 512 {
            return Err(InnerError::BadData.into());
        }

        let length = u32::try_from(suffix.len()).map_err(|_| InnerError::BadData)?.to_le_bytes();
        let data = [
            &discriminator(b"global:authorize_intent")[..],
            self.check.get(8..).ok_or(InnerError::BadData)?,
            owner.as_ref(),
            signature,
            &length,
            suffix,
        ]
        .concat();
        self.call_registry(&data)?;

        Ok(CheckedIntent(self))
    }

    fn call_named_check(&self, name: &[u8]) -> ProgramResult {
        if self.check.get(..8) != Some(&discriminator(name)[..]) {
            return Err(InnerError::WrongCheck.into());
        }

        self.call_registry(self.check)
    }

    fn call_registry(&self, data: &[u8]) -> ProgramResult {
        let metas: Vec<InstructionAccount<'_>> = (0..)
            .zip(self.accounts)
            .map(|(at, view)| {
                let writes = (at == FEE_PAYER || at == SNAPSHOT) && view.is_writable();

                InstructionAccount::new(view.address(), writes, view.is_signer())
            })
            .collect();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data };

        invoke_signed_with_slice(&instruction, self.accounts, &[])
    }

    /// An instruction may not call the program that runs the intent, so an intent cannot act as it.
    fn invoke(&self, instruction: &IndexedInstruction<'_>, indexed: &[AccountView]) -> ProgramResult {
        let view = |index: u8| indexed.get(usize::from(index)).ok_or(InnerError::WrongAccount);
        let program = view(instruction.program)?.address();

        if program == self.signer.program() {
            return Err(InnerError::CallsCaller.into());
        }

        let views =
            instruction.accounts.iter().map(|meta| view(meta.account).copied()).collect::<Result<Vec<_>, _>>()?;
        let metas = instruction
            .accounts
            .iter()
            .zip(&views)
            .map(|(meta, view)| {
                let role = meta.role().map_err(|_| InnerError::BadData)?;

                Ok(InstructionAccount::new(view.address(), role.writable(), role.signer()))
            })
            .collect::<Result<Vec<_>, InnerError>>()?;
        let cpi = InstructionView { program_id: program, accounts: &metas, data: instruction.data };
        let seeds: Vec<Seed<'_>> = self.signer.seeds().iter().map(|seed| Seed::from(*seed)).collect();

        invoke_signed_with_slice(&cpi, &views, &[Signer::from(seeds.as_slice())])
    }
}

impl CheckedIntent<'_> {
    /// Runs the checked instructions as the PDA, then `assert_intent` when the check wrote guards.
    pub fn run(self) -> ProgramResult {
        let intent = self.0;
        let indexed = intent.accounts.get(CHECK_FIXED_ACCOUNTS..).ok_or(InnerError::WrongAccount)?;

        for instruction in IndexedInstructions::parse(intent.data.instructions).map_err(|_| InnerError::BadData)? {
            let instruction = instruction.map_err(|_| InnerError::BadData)?;
            intent.invoke(&instruction, indexed)?;
        }

        match intent.data.asserted {
            true => intent.assert(indexed),
            false => Ok(()),
        }
    }
}

impl InnerIntent<'_> {
    /// `assert_intent` with the fee payer, the snapshot, and the guarded accounts.
    fn assert(&self, indexed: &[AccountView]) -> ProgramResult {
        let guarded = indexed.get(self.data.guarded_range()?).ok_or(InnerError::WrongAccount)?;
        let payer = self.accounts.get(FEE_PAYER).ok_or(InnerError::WrongAccount)?;
        let snapshot = self.accounts.get(SNAPSHOT).ok_or(InnerError::WrongAccount)?;
        let views: Vec<AccountView> = [*payer, *snapshot].into_iter().chain(guarded.iter().copied()).collect();
        let metas: Vec<InstructionAccount<'_>> =
            (0..).zip(&views).map(|(at, view)| InstructionAccount::new(view.address(), at < 2, false)).collect();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data: &ASSERT_INTENT };

        invoke_signed_with_slice(&instruction, &views, &[])
    }
}

/// What the registry returned, which must come from the registry itself.
fn registry_return() -> Result<Vec<u8>, InnerError> {
    match get_return_data() {
        Some(returned) if *returned.program_id() == REGISTRY => Ok(returned.as_slice().to_vec()),
        _ => Err(InnerError::NoText),
    }
}
