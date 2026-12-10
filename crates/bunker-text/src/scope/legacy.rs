//! The scope mode byte of a bunker from before the admin intents, and the scope that the migration
//! gives its new bunker. Only the migration reads this byte. Every other reader takes a
//! [`ScopeMode`], which refuses the bytes of narrow only and frozen.

use super::admin::{
    ADD_VAULT_RULE, CONFIGURE_RULE, NARROW_SCOPE_RULE, SET_OWNER_ED25519_RULE, SET_OWNER_ML_DSA_44_RULE,
    WIDEN_SCOPE_RULE,
};
use super::{ScopeError, ScopeMode};

/// A mode of the old ratchet, as the old header's `scope_mode` byte holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyScopeMode {
    Open,
    Scoped,
    NarrowOnly,
    Frozen,
}

impl TryFrom<u8> for LegacyScopeMode {
    type Error = ScopeError;

    fn try_from(byte: u8) -> Result<Self, ScopeError> {
        Self::ALL.into_iter().find(|mode| mode.get() == byte).ok_or(ScopeError::BadMode)
    }
}

/// The mode of a migrated bunker, and the admin rules that the migration adds to the old entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MigratedScope {
    pub mode: ScopeMode,
    pub admin_rules: &'static [&'static str],
}

impl LegacyScopeMode {
    pub const ALL: [Self; 4] = [Self::Open, Self::Scoped, Self::NarrowOnly, Self::Frozen];

    pub fn get(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Scoped => 1,
            Self::NarrowOnly => 2,
            Self::Frozen => 3,
        }
    }

    /// A scope permits the same scope changes after the migration as before. The old scope did not
    /// limit the message age, and no old bunker could change its owner or add a vault. So each
    /// scoped bunker gets the rules of all three. The scope applies to every vault of the bunker,
    /// so a new vault runs no more intents.
    pub fn migrated(self) -> MigratedScope {
        let (mode, admin_rules): (ScopeMode, &'static [&'static str]) = match self {
            Self::Open => (ScopeMode::Open, &[]),
            Self::Scoped => (
                ScopeMode::Scoped,
                &[
                    WIDEN_SCOPE_RULE,
                    NARROW_SCOPE_RULE,
                    SET_OWNER_ED25519_RULE,
                    SET_OWNER_ML_DSA_44_RULE,
                    CONFIGURE_RULE,
                    ADD_VAULT_RULE,
                ],
            ),
            Self::NarrowOnly => (
                ScopeMode::Scoped,
                &[NARROW_SCOPE_RULE, SET_OWNER_ED25519_RULE, SET_OWNER_ML_DSA_44_RULE, CONFIGURE_RULE, ADD_VAULT_RULE],
            ),
            Self::Frozen => {
                (ScopeMode::Scoped, &[SET_OWNER_ED25519_RULE, SET_OWNER_ML_DSA_44_RULE, CONFIGURE_RULE, ADD_VAULT_RULE])
            }
        };

        MigratedScope { mode, admin_rules }
    }
}
