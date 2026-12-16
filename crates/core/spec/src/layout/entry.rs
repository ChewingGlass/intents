//! How the entries of a table are read from its bytes. The entry type chooses: a Pod entry is a
//! plain cast with no loop, and an entry that holds a checked enum checks each entry's tags at the
//! read.

use bytemuck::Pod;

use crate::SpecError;

pub trait Entry: Copy + 'static {
    fn entries(bytes: &[u8]) -> Result<&[Self], SpecError>;
}

impl<T: Pod> Entry for T {
    fn entries(bytes: &[u8]) -> Result<&[Self], SpecError> {
        bytemuck::try_cast_slice(bytes).map_err(|_| SpecError::OutOfBounds)
    }
}

/// Declares that the entry types hold a checked enum, so a table of them is a checked cast. An
/// unknown tag or padding that is not zero is `BadCode`.
macro_rules! checked_entry {
    ($($entry:ty),+ $(,)?) => {
        $(
            impl $crate::layout::Entry for $entry {
                fn entries(bytes: &[u8]) -> Result<&[Self], $crate::SpecError> {
                    bytemuck::checked::try_cast_slice(bytes).map_err(|error| match error {
                        bytemuck::checked::CheckedCastError::InvalidBitPattern => $crate::SpecError::BadCode,
                        bytemuck::checked::CheckedCastError::PodCastError(_) => $crate::SpecError::OutOfBounds,
                    })
                }
            }
        )+
    };
}

pub(crate) use checked_entry;
