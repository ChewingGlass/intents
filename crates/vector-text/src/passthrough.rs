use pinocchio::error::ProgramError;
use vector_signer::VectorInstruction;

#[allow(clippy::as_conversions, reason = "Vector defines a repr(u8) wire discriminator")]
pub const ADVANCE: u8 = VectorInstruction::Advance as u8;
#[allow(clippy::as_conversions, reason = "Vector defines a repr(u8) wire discriminator")]
pub const PASSTHROUGH: u8 = VectorInstruction::Passthrough as u8;
pub const MAX_INNER_ACCOUNTS: u8 = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SigningMode {
    Vector,
    System,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Call<'a> {
    pub accounts: usize,
    pub data: &'a [u8],
}

/// A Vector passthrough with one signer.
#[derive(Clone, Copy, Debug)]
pub struct Passthrough<'a> {
    pub mode: SigningMode,
    calls: Calls<'a>,
}

impl<'a> TryFrom<&'a [u8]> for Passthrough<'a> {
    type Error = ProgramError;

    fn try_from(data: &'a [u8]) -> Result<Self, Self::Error> {
        let (mode, count, bytes) = match data {
            [PASSTHROUGH, 1, 0, count, bytes @ ..] if *count > 0 => (SigningMode::Vector, count, bytes),
            [PASSTHROUGH, 1, 1, count, bytes @ ..] if *count > 0 => (SigningMode::System, count, bytes),
            _ => return Err(ProgramError::InvalidInstructionData),
        };
        let calls = Calls { count: *count, bytes };
        let mut check = calls;

        for call in check.by_ref() {
            call?;
        }

        if !check.bytes.is_empty() {
            return Err(ProgramError::InvalidInstructionData);
        }

        Ok(Self { mode, calls })
    }
}

impl<'a> Passthrough<'a> {
    pub fn call_count(&self) -> u8 {
        self.calls.count
    }

    pub fn calls(&self) -> Calls<'a> {
        self.calls
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Calls<'a> {
    count: u8,
    bytes: &'a [u8],
}

impl<'a> Calls<'a> {
    fn read(&mut self) -> Option<Call<'a>> {
        let (&[accounts, lo, hi], rest) = self.bytes.split_first_chunk()?;

        if accounts > MAX_INNER_ACCOUNTS {
            return None;
        }

        let (data, tail) = rest.split_at_checked(usize::from(u16::from_le_bytes([lo, hi])))?;
        self.bytes = tail;

        Some(Call { accounts: usize::from(accounts), data })
    }
}

impl<'a> Iterator for Calls<'a> {
    type Item = Result<Call<'a>, ProgramError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.count = self.count.checked_sub(1)?;
        let call = self.read().ok_or(ProgramError::InvalidInstructionData);

        if call.is_err() {
            self.count = 0;
        }

        Some(call)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(usize::from(self.count)))
    }
}

#[cfg(test)]
mod tests;

#[cfg(kani)]
mod proofs;
