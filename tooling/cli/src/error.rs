//! The error of a command: a message for the person who runs it.

use std::fmt;

/// Every error and every message converts into it with `?`. It does not implement
/// `std::error::Error`, because that would make its blanket `From` overlap `From<CliError>`.
#[derive(Debug, PartialEq, Eq)]
pub struct CliError(String);

impl<E: Into<Box<dyn std::error::Error>>> From<E> for CliError {
    fn from(error: E) -> Self {
        Self(error.into().to_string())
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
