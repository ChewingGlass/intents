//! The one `unsafe` impl of the spec crate. bytemuck's derive requires `T: Pod` for `Table<T>`, and
//! an entry with a checked enum is not Pod.

use bytemuck::Pod;

use super::refs::Table;

// SAFETY: `Table<T>` holds two plain integers (`TableRefV1`: a `PodU16` and a `u8`) and a zero-size
// `PhantomData`, never a `T`. It has no padding, and every bit pattern is a valid value.
unsafe impl<T: 'static> Pod for Table<T> {}

const _: () = assert!(core::mem::size_of::<Table<u8>>() == 3);
const _: () = assert!(core::mem::align_of::<Table<u8>>() == 1);
