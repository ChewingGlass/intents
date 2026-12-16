//! The runtime of `#[wire_enum]`: a value that a tagged union's payload holds, and the reader and
//! writer that lay those values out in order.

use super::refs::{Index, Range, Text};
use crate::{SpecError, ValueRef, ValueRefV1};

/// A value of a fixed number of bytes in a tagged union's payload.
pub trait WirePart: Sized {
    const LEN: usize;

    fn read(reader: &mut PayloadReader<'_>) -> Result<Self, SpecError>;

    fn write(self, writer: &mut PayloadWriter<'_>);
}

/// Reads the parts of a payload from its front.
pub struct PayloadReader<'a> {
    rest: &'a [u8],
}

impl<'a> PayloadReader<'a> {
    pub fn new(payload: &'a [u8]) -> Self {
        Self { rest: payload }
    }

    pub fn part<T: WirePart>(&mut self) -> Result<T, SpecError> {
        T::read(self)
    }

    pub fn bytes<const N: usize>(&mut self) -> Result<[u8; N], SpecError> {
        let (taken, rest) = self.rest.split_first_chunk::<N>().ok_or(SpecError::BadCode)?;
        self.rest = rest;

        Ok(*taken)
    }

    /// The bytes after the last part are zero, so that one value has one encoding.
    pub fn finish(self) -> Result<(), SpecError> {
        match self.rest.iter().all(|byte| *byte == 0) {
            true => Ok(()),
            false => Err(SpecError::BadCode),
        }
    }
}

/// Writes the parts of a payload from its front. The derive asserts that every variant fits the
/// payload, so a part never runs past its end.
pub struct PayloadWriter<'a> {
    rest: &'a mut [u8],
}

impl<'a> PayloadWriter<'a> {
    pub fn new(payload: &'a mut [u8]) -> Self {
        Self { rest: payload }
    }

    pub fn part<T: WirePart>(&mut self, value: T) {
        value.write(self);
    }

    pub fn bytes<const N: usize>(&mut self, bytes: [u8; N]) {
        if let Some((head, tail)) = core::mem::take(&mut self.rest).split_first_chunk_mut::<N>() {
            *head = bytes;
            self.rest = tail;
        }
    }
}

impl WirePart for u8 {
    const LEN: usize = 1;

    fn read(reader: &mut PayloadReader<'_>) -> Result<Self, SpecError> {
        reader.bytes::<1>().map(|[byte]| byte)
    }

    fn write(self, writer: &mut PayloadWriter<'_>) {
        writer.bytes([self]);
    }
}

/// Little-endian.
impl WirePart for u16 {
    const LEN: usize = 2;

    fn read(reader: &mut PayloadReader<'_>) -> Result<Self, SpecError> {
        reader.bytes().map(u16::from_le_bytes)
    }

    fn write(self, writer: &mut PayloadWriter<'_>) {
        writer.bytes(self.to_le_bytes());
    }
}

impl<M> WirePart for Index<M> {
    const LEN: usize = 1;

    fn read(reader: &mut PayloadReader<'_>) -> Result<Self, SpecError> {
        reader.part().map(Index::new)
    }

    fn write(self, writer: &mut PayloadWriter<'_>) {
        writer.part(u8::from(self));
    }
}

impl<M> WirePart for Range<M> {
    const LEN: usize = 2;

    fn read(reader: &mut PayloadReader<'_>) -> Result<Self, SpecError> {
        let [first, count] = reader.bytes()?;

        Ok(Range::new(first, count))
    }

    fn write(self, writer: &mut PayloadWriter<'_>) {
        writer.bytes([self.first(), self.count()]);
    }
}

impl WirePart for Text {
    const LEN: usize = 4;

    fn read(reader: &mut PayloadReader<'_>) -> Result<Self, SpecError> {
        reader.bytes().map(Text::from_bytes)
    }

    fn write(self, writer: &mut PayloadWriter<'_>) {
        writer.bytes(self.to_bytes());
    }
}

impl WirePart for ValueRef {
    const LEN: usize = 2;

    fn read(reader: &mut PayloadReader<'_>) -> Result<Self, SpecError> {
        let [source, index] = reader.bytes()?;

        ValueRef::try_from(ValueRefV1 { source, index })
    }

    fn write(self, writer: &mut PayloadWriter<'_>) {
        let ValueRefV1 { source, index } = self.into();

        writer.bytes([source, index]);
    }
}
