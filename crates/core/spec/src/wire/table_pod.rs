//! The two `unsafe` impls of the spec crate. bytemuck's Pod derive requires every type parameter to
//! be Pod, and an entry type or a checked enum is not always Pod.

use bytemuck::Pod;

use super::checked::Checked;
use super::refs::Table;

// SAFETY: `Table<T>` holds two plain integers (`TableRefV1`: a `PodU16` and a `u8`) and a zero-size
// `PhantomData`, never a `T`. It has no padding, and every bit pattern is a valid value.
unsafe impl<T: 'static> Pod for Table<T> {}

const _: () = assert!(core::mem::size_of::<Table<u8>>() == 3);
const _: () = assert!(core::mem::align_of::<Table<u8>>() == 1);

// SAFETY: `Checked<E, N>` holds only a `[u8; N]` and a zero-size `PhantomData`, never an `E`. It has
// no padding, and every bit pattern is a valid value. `get` checks the bytes as an `E` at the read.
unsafe impl<E: 'static, const N: usize> Pod for Checked<E, N> {}
