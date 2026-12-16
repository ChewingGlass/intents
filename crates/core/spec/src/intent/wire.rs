//! The intent's options and the flags that store them.

use crate::layout::wire_flags;
use crate::SpecError;

wire_flags! {
    /// The opt-outs of the intent checks. Bit 0 once let an intent name an unapproved
    /// implementation. No flag names it, so no intent can waive the approval that `begin_intent`
    /// checks.
    pub struct IntentFlags {
        NO_ASSERTIONS = 2,
        NO_VERIFY_INTENT = 4,
    }
}

/// The intent options. The checks default to on, so the flags store the opt-outs and a zero byte is
/// the default. `begin_intent` writes the guards that `end_intent` evaluates, so an intent without
/// `verify_intent` has no assertions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntentOptions {
    pub assertions: bool,
    pub verify_intent: bool,
}

impl Default for IntentOptions {
    fn default() -> Self {
        Self { assertions: true, verify_intent: true }
    }
}

impl IntentOptions {
    pub fn to_flags(self) -> IntentFlags {
        IntentFlags::empty()
            .with(IntentFlags::NO_ASSERTIONS, !self.assertions)
            .with(IntentFlags::NO_VERIFY_INTENT, !self.verify_intent)
    }

    pub fn from_flags(flags: IntentFlags) -> Result<Self, SpecError> {
        let flags = flags.known()?;
        let verify_intent = !flags.contains(IntentFlags::NO_VERIFY_INTENT);

        Ok(Self { assertions: verify_intent && !flags.contains(IntentFlags::NO_ASSERTIONS), verify_intent })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_options_are_a_zero_byte() {
        assert_eq!(IntentOptions::default().to_flags(), IntentFlags::empty());
        assert_eq!(IntentOptions::from_flags(IntentFlags::empty()), Ok(IntentOptions::default()));

        let options = IntentOptions { assertions: false, verify_intent: false };
        assert_eq!(IntentOptions::from_flags(options.to_flags()), Ok(options));
        assert_eq!(IntentOptions::from_flags(IntentFlags::from_bits(8)), Err(SpecError::BadCode));
    }

    /// The guards need `verify_intent`, so turning it off turns them off too.
    #[test]
    fn no_verify_intent_means_no_assertions() {
        let unverified = IntentOptions::from_flags(IntentFlags::NO_VERIFY_INTENT).unwrap();

        assert_eq!(unverified, IntentOptions { assertions: false, verify_intent: false });
    }

    /// The bit that once waived approval is refused, so no intent can turn the check off (F44).
    #[test]
    fn no_flag_waives_approval() {
        assert_eq!(IntentOptions::from_flags(IntentFlags::from_bits(1)), Err(SpecError::BadCode));
    }
}
