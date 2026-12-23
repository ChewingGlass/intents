//! A program's error, worded for the person who signs.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrorText {
    pub name: &'static str,
    pub message: &'static str,
}

pub const fn text(name: &'static str, message: &'static str) -> ErrorText {
    ErrorText { name, message }
}

/// The error of `code` in a table whose first entry has the code `first`.
pub fn error_at(errors: &'static [ErrorText], first: u32, code: u32) -> Option<&'static ErrorText> {
    errors.get(usize::try_from(code.checked_sub(first)?).ok()?)
}
