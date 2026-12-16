//! A reference to another document by its id and its name.

use bytemuck::{Pod, Zeroable};

use crate::wire::DocumentIdV1;
use crate::Text;

/// An interface, an implementation or a circuit that a document names. `name` holds its name, such
/// as `private.shield`, because the id holds only its hash. An empty name names no document.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct DocumentRefV1 {
    pub id: DocumentIdV1,
    pub name: Text,
}

const _: () = assert!(core::mem::size_of::<DocumentRefV1>() == 74);

impl DocumentRefV1 {
    pub fn is_empty(&self) -> bool {
        self.name.is_empty()
    }
}
