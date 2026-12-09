use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use pinocchio::cpi::{get_return_data, invoke_signed_with_slice, Seed, Signer};
use pinocchio::error::ProgramError;
use pinocchio::instruction::{InstructionAccount, InstructionView};
use pinocchio::{AccountView, Address, ProgramResult};
use sdp_intents_owner_schemes::OwnerSignature;
use sdp_intents_spec::builder::{IndexedInstruction, IndexedInstructions, IndexedMetaV1};
use sdp_intents_spec::labels::Labels;
use sdp_intents_spec::verify_args::SnapshotPlace;
use sdp_intents_spec::{Address as SpecAddress, ASSERT_INTENT};

use crate::check_data::CheckData;
use crate::fresh::FreshAccount;
use crate::{discriminator, InnerError, PdaSigner, RentPolicy, SignedTextPolicy, REGISTRY};

/// The check's fee payer, rent payer, two indexes, and two versions.
const CHECK_FIXED_ACCOUNTS: usize = 6;
/// The check's fee payer, which funds a guard snapshot account, and that account, which the System
/// program follows. A check that returns its guards names neither of the last two.
const FEE_PAYER: usize = 0;
const SNAPSHOT: usize = 6;
const SNAPSHOT_ACCOUNTS: usize = 2;

/// An intent that a PDA may run once the registry checks it.
pub struct InnerIntent<'a> {
    accounts: &'a [AccountView],
    check: &'a [u8],
    data: CheckData<'a>,
    signer: PdaSigner<'a>,
}

/// An intent that the registry checked, which only [`CheckedIntent::run`] consumes, with the guards
/// that the check returned when it returns them.
#[must_use = "a checked intent does nothing until it runs"]
pub struct CheckedIntent<'a> {
    intent: InnerIntent<'a>,
    guards: Vec<u8>,
}

/// What a check returned: its guards, when it returns them, and its own return data.
struct Returned {
    guards: Vec<u8>,
    payload: Vec<u8>,
}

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

/// The owner's signature, and the off-chain message header that the registry rebuilds around the
/// text. An empty header is the raw text.
#[derive(Clone, Copy)]
pub struct OwnerSigned<'s> {
    pub signature: OwnerSignature<'s>,
    pub envelope: &'s [u8],
}

/// Which registry authorization a program asks for. `CheckedOnly` refuses a witness whose intent
/// output nothing checks when it runs, such as a Squads transaction with no stored checks. The
/// program picks it from its own state, never from the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputPolicy {
    AnyWitness,
    CheckedOnly,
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
        let signer = SpecAddress(self.signer.address().to_bytes());

        Ok(labels.hinted_label(self.data.hints, &signer).map(ToOwned::to_owned))
    }

    /// The check's expiry, which a signed text names.
    pub fn expires_at(&self) -> u64 {
        self.data.expires_at
    }

    /// Calls `check_intent` with the check's data.
    pub fn check(self) -> Result<CheckedIntent<'a>, ProgramError> {
        self.call_named_check(b"global:check_intent")?;
        let guards = self.returned(false)?.guards;

        Ok(CheckedIntent { intent: self, guards })
    }

    /// Calls `check_intent_message` with the check's data, and returns the intent's part of the
    /// message that the registry rendered.
    pub fn checked_text(self) -> Result<CheckedText<'a>, ProgramError> {
        self.call_named_check(b"global:check_intent_message")?;
        let Returned { guards, payload: text } = self.returned(true)?;

        Ok(CheckedText { intent: CheckedIntent { intent: self, guards }, text })
    }

    /// Calls `check_intent_digest` with the check's data, and returns the SHA-256 of the intent's
    /// part of the message that the registry rendered, as [`Self::checked_text`] renders it.
    pub fn checked_digest(self) -> Result<CheckedDigest<'a>, ProgramError> {
        self.call_named_check(b"global:check_intent_digest")?;
        let Returned { guards, payload } = self.returned(true)?;
        let digest = payload.try_into().map_err(|_| InnerError::NoText)?;

        Ok(CheckedDigest { intent: CheckedIntent { intent: self, guards }, digest })
    }

    pub fn authorized(
        self,
        owner: &Address,
        signed: OwnerSigned<'_>,
        suffix: &[u8],
        outputs: OutputPolicy,
    ) -> Result<CheckedIntent<'a>, ProgramError> {
        if self.check.get(..8) != Some(&discriminator(b"global:check_intent_digest")[..]) {
            return Err(InnerError::WrongCheck.into());
        }

        if suffix.len() > 512 {
            return Err(InnerError::BadData.into());
        }

        let length = u32::try_from(suffix.len()).map_err(|_| InnerError::BadData)?.to_le_bytes();
        let signature = signed.signature.bytes();
        let signature_length = u32::try_from(signature.len()).map_err(|_| InnerError::BadData)?.to_le_bytes();
        let envelope_length = u32::try_from(signed.envelope.len()).map_err(|_| InnerError::BadData)?.to_le_bytes();
        let instruction: &[u8] = match outputs {
            OutputPolicy::AnyWitness => b"global:authorize_intent",
            OutputPolicy::CheckedOnly => b"global:authorize_checked_intent",
        };
        let data = [
            &discriminator(instruction)[..],
            self.check.get(8..).ok_or(InnerError::BadData)?,
            owner.as_ref(),
            &[signed.signature.kind()],
            &signature_length,
            signature,
            &length,
            suffix,
            &envelope_length,
            signed.envelope,
        ]
        .concat();
        self.call_registry(&data)?;
        let guards = self.returned(false)?.guards;

        Ok(CheckedIntent { intent: self, guards })
    }

    /// The check's return data, split into the guards that it returns and its own data. A check that
    /// returns no guards and no data of its own returns nothing to read.
    fn returned(&self, has_payload: bool) -> Result<Returned, InnerError> {
        if self.data.place != SnapshotPlace::Returned {
            let payload = if has_payload { registry_return()? } else { Vec::new() };

            return Ok(Returned { guards: Vec::new(), payload });
        }

        let data = registry_return()?;
        let (len, rest) = data.split_first_chunk::<2>().ok_or(InnerError::BadData)?;
        let (guards, payload) =
            rest.split_at_checked(usize::from(u16::from_le_bytes(*len))).ok_or(InnerError::BadData)?;

        Ok(Returned { guards: guards.to_vec(), payload: payload.to_vec() })
    }

    /// Where the accounts that the instructions name by index start: after the snapshot accounts
    /// when the check writes its guards to the snapshot account.
    fn indexed_start(&self) -> usize {
        match self.data.place {
            SnapshotPlace::Account => CHECK_FIXED_ACCOUNTS.saturating_add(SNAPSHOT_ACCOUNTS),
            SnapshotPlace::Off | SnapshotPlace::Returned => CHECK_FIXED_ACCOUNTS,
        }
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
                let snapshot = at == SNAPSHOT && self.data.place == SnapshotPlace::Account;
                let writes = (at == FEE_PAYER || snapshot) && view.is_writable();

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

                if role.signer() && view.address() != self.signer.address() && FreshAccount::of(view).is_none() {
                    return Err(InnerError::SignerNotNew.into());
                }
            }
        }

        Ok(())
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
            .map(|(meta, view)| cpi_meta(meta, view.address()))
            .collect::<Result<Vec<_>, _>>()?;
        let cpi = InstructionView { program_id: program, accounts: &metas, data: instruction.data };

        if metas.iter().any(|meta| meta.is_signer && meta.address == self.signer.address()) {
            let seeds: Vec<Seed<'_>> = self.signer.seeds().iter().map(|seed| Seed::from(*seed)).collect();

            return invoke_signed_with_slice(&cpi, &views, &[Signer::from(seeds.as_slice())]);
        }

        invoke_signed_with_slice(&cpi, &views, &[])
    }
}

fn cpi_meta<'a>(meta: &IndexedMetaV1, address: &'a Address) -> Result<InstructionAccount<'a>, InnerError> {
    let role = meta.role().map_err(|_| InnerError::BadData)?;

    Ok(InstructionAccount::new(address, role.writable(), role.signer()))
}

impl CheckedIntent<'_> {
    /// Runs the checked instructions as the PDA, then evaluates the guards that the check wrote or
    /// returned.
    pub fn run(self) -> ProgramResult {
        let intent = &self.intent;
        let indexed = intent.accounts.get(intent.indexed_start()..).ok_or(InnerError::WrongAccount)?;
        let instructions = IndexedInstructions::parse(intent.data.instructions).map_err(|_| InnerError::BadData)?;
        intent.check_signers(instructions, indexed)?;

        for instruction in instructions {
            let instruction = instruction.map_err(|_| InnerError::BadData)?;
            intent.invoke(&instruction, indexed)?;
        }

        let guarded = indexed.get(intent.data.guarded_range()?).ok_or(InnerError::WrongAccount)?;

        match intent.data.place {
            SnapshotPlace::Off => Ok(()),
            SnapshotPlace::Account => intent.assert_snapshot(guarded),
            SnapshotPlace::Returned => assert_guards(&self.guards, guarded),
        }
    }
}

impl InnerIntent<'_> {
    /// `assert_intent` with the fee payer, the snapshot account, and the other guarded accounts.
    fn assert_snapshot(&self, guarded: &[AccountView]) -> ProgramResult {
        let payer = self.accounts.get(FEE_PAYER).ok_or(InnerError::WrongAccount)?;
        let snapshot = self.accounts.get(SNAPSHOT).ok_or(InnerError::WrongAccount)?;
        let guarded = guarded.iter().filter(|view| view.address() != payer.address()).copied();
        let views: Vec<AccountView> = [*payer, *snapshot].into_iter().chain(guarded).collect();
        let metas: Vec<InstructionAccount<'_>> =
            (0..).zip(&views).map(|(at, view)| InstructionAccount::new(view.address(), at < 2, false)).collect();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data: &ASSERT_INTENT };

        invoke_signed_with_slice(&instruction, &views, &[])
    }
}

/// `assert_guards` with the guards that the check returned, and the guarded accounts.
fn assert_guards(guards: &[u8], guarded: &[AccountView]) -> ProgramResult {
    let len = u32::try_from(guards.len()).map_err(|_| InnerError::BadData)?.to_le_bytes();
    let data = [&discriminator(b"global:assert_guards")[..], &len, guards].concat();
    let metas: Vec<InstructionAccount<'_>> =
        guarded.iter().map(|view| InstructionAccount::new(view.address(), false, false)).collect();
    let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data: &data };

    invoke_signed_with_slice(&instruction, guarded, &[])
}

/// What the registry returned, which must come from the registry itself.
fn registry_return() -> Result<Vec<u8>, InnerError> {
    match get_return_data() {
        Some(returned) if *returned.program_id() == REGISTRY => Ok(returned.as_slice().to_vec()),
        _ => Err(InnerError::NoText),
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
