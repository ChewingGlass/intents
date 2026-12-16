//! How the entries of a table are read from its bytes: a plain cast with no loop. An entry that holds
//! an enum holds it as `Checked`, which checks the field when it is read.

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
