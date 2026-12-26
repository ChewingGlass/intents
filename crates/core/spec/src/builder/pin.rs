//! Builder pins follow the version and approval lists of an implementation index.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

use crate::wire::{PodU64, Reserved, SemverV1};
use crate::Address;

const PIN_VERSION: u8 = 1;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct BuilderPinV1 {
    wire_version: u8,
    reserved: Reserved<1>,
    version: SemverV1,
    program: Address,
    deployment_slot: PodU64,
}

const _: () = {
    assert!(core::mem::size_of::<BuilderPinV1>() == 48);
};

impl BuilderPinV1 {
    pub fn new(version: SemverV1, pin: BuilderPin) -> Self {
        Self {
            wire_version: PIN_VERSION,
            reserved: Reserved::ZERO,
            version,
            program: pin.program,
            deployment_slot: PodU64::new(pin.deployment_slot),
        }
    }

    #[inline]
    pub fn parse_slice(bytes: &[u8]) -> Option<&[Self]> {
        let pins = bytemuck::try_cast_slice::<_, Self>(bytes).ok()?;

        pins.iter().all(|pin| pin.wire_version == PIN_VERSION && pin.reserved.is_zero()).then_some(pins)
    }

    pub fn version(&self) -> &SemverV1 {
        &self.version
    }

    pub fn pin(&self) -> BuilderPin {
        BuilderPin { program: self.program, deployment_slot: self.deployment_slot.get() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuilderPin {
    pub program: Address,
    pub deployment_slot: u64,
}
