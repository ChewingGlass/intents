//! The two directions of a scope change. `widen_scope` adds entries and can make a scoped vault
//! open. `narrow_scope` removes entries and can make an open vault scoped. So a scope that permits
//! only `narrow_scope` never runs more intents, and one that permits neither never changes.

use super::{ScopeMode, ScopeRule};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeChangeError {
    /// A widening names a mode that runs fewer intents, or a narrowing one that runs more.
    WrongDirection,
    /// The change adds or removes no entry and keeps the mode.
    NoChange,
}

/// A change that [`ScopeWidening::new`] checked against the current mode. It adds entries, and it
/// never removes one or makes the vault run fewer intents.
#[derive(Clone, Copy, Debug)]
pub struct ScopeWidening<'a> {
    add: &'a [ScopeRule<'a>],
    mode: ScopeMode,
}

impl<'a> ScopeWidening<'a> {
    pub fn new(current: ScopeMode, add: &'a [ScopeRule<'a>], mode: ScopeMode) -> Result<Self, ScopeChangeError> {
        if !mode.permits_all_of(current) {
            return Err(ScopeChangeError::WrongDirection);
        }

        if add.is_empty() && mode == current {
            return Err(ScopeChangeError::NoChange);
        }

        Ok(Self { add, mode })
    }

    pub fn add(&self) -> &'a [ScopeRule<'a>] {
        self.add
    }

    /// The mode after the change.
    pub fn mode(&self) -> ScopeMode {
        self.mode
    }
}

/// A change that [`ScopeNarrowing::new`] checked against the current mode. It removes entries, and
/// it never adds one or makes the vault run more intents.
#[derive(Clone, Copy, Debug)]
pub struct ScopeNarrowing<'a> {
    remove: &'a [ScopeRule<'a>],
    mode: ScopeMode,
}

impl<'a> ScopeNarrowing<'a> {
    pub fn new(current: ScopeMode, remove: &'a [ScopeRule<'a>], mode: ScopeMode) -> Result<Self, ScopeChangeError> {
        if !current.permits_all_of(mode) {
            return Err(ScopeChangeError::WrongDirection);
        }

        if remove.is_empty() && mode == current {
            return Err(ScopeChangeError::NoChange);
        }

        Ok(Self { remove, mode })
    }

    pub fn remove(&self) -> &'a [ScopeRule<'a>] {
        self.remove
    }

    /// The mode after the change.
    pub fn mode(&self) -> ScopeMode {
        self.mode
    }
}
