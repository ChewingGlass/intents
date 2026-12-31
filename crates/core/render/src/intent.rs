//! The implementation identity, outcome, and checks of one signed intent, at the top of a message
//! or nested in an outer intent's outcome.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use intents_engine::Chain;
use intents_spec::values::mint::NATIVE_MINT_DECIMALS;
#[cfg(not(target_os = "solana"))]
use intents_spec::Address;
use intents_spec::{Implementation, RecipeKind};

use crate::template::{push_amount, Column};
use crate::values::Values;
use crate::RenderError;

/// One intent's part of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessagePart {
    pub implementation: String,
    pub outcome: String,
    pub details: String,
    /// The payers that the `Rent:` and `Fee:` lines name. Only a transaction's text has them.
    #[cfg(not(target_os = "solana"))]
    pub payers: PayerNames,
}

/// How a transaction's text names its fee payer and its rent payer. A payer is `None` when it is the
/// intent's one signer input, which the outcome names already.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PayerNames {
    pub fee: Option<String>,
    pub rent: Option<String>,
}

impl MessagePart {
    /// The most that the rent payer spends, in SOL. A segment that creates no account states none.
    #[cfg(not(target_os = "solana"))]
    pub fn with_rent_cap(self, rent_cap: u64) -> Self {
        match rent_cap {
            0 => self,
            _ => {
                let rent = rent_text(rent_cap, self.payers.rent.as_deref());
                let details = match self.details.is_empty() {
                    true => rent,
                    false => format!("{}\n{rent}", self.details),
                };

                Self { details, ..self }
            }
        }
    }

    /// The canonical text that the registry checks against the owner's signature.
    pub fn text(&self) -> String {
        let body = String::from_utf8(self.body()).unwrap_or_default();

        [self.implementation.as_str(), "\n\n", &body].concat()
    }

    /// The outcome, then the details after a blank line. A part with no details ends at its outcome.
    pub(crate) fn body(&self) -> Vec<u8> {
        let mut body = self.outcome.as_bytes().to_vec();
        push_details(self.details.as_bytes(), &mut body);

        body
    }
}

#[cfg(test)]
impl MessagePart {
    pub(crate) fn of(implementation: &str, outcome: &str, details: &str) -> Self {
        let [implementation, outcome, details] = [implementation, outcome, details].map(String::from);

        Self { implementation, outcome, details, payers: PayerNames::default() }
    }
}

/// The details after the outcome, after a blank line.
fn push_details(details: &[u8], out: &mut Vec<u8>) {
    if !details.is_empty() {
        out.extend_from_slice(b"\n\n");
        out.extend_from_slice(details);
    }
}

/// Where an intent's part goes: at the top of a message, or nested in an outer intent's outcome.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Top,
    Nested,
}

impl MessagePart {
    /// The part as a nested block: the id line, the outcome, then the checks, with no blank line
    /// between them. An outer template indents it under the placeholder that names it.
    pub fn nested_text(&self) -> String {
        [self.implementation.as_str(), &self.outcome, &self.details]
            .into_iter()
            .filter(|section| !section.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The `Rent:` line of a signed Vector text. `payer` is the printed name of the rent payer.
pub fn rent_line(rent_cap: u64, payer: &str) -> String {
    rent_text(rent_cap, Some(payer))
}

fn rent_text(rent_cap: u64, payer: Option<&str>) -> String {
    let mut out = Vec::new();
    push_rent_line(&mut out, rent_cap, payer);

    String::from_utf8(out).unwrap_or_default()
}

/// [`rent_line`] at the end of `out`. The line names no payer when `payer` is `None`.
pub(crate) fn push_rent_line(out: &mut Vec<u8>, rent_cap: u64, payer: Option<&str>) {
    out.extend_from_slice(b"Rent: up to ");
    push_sol(out, rent_cap);
    out.extend_from_slice(b" SOL");

    if let Some(payer) = payer {
        out.extend_from_slice(b" from ");
        out.extend_from_slice(payer.as_bytes());
    }
}

/// Lamports as SOL, such as `0.00148844`.
pub fn sol(lamports: u64) -> String {
    let mut out = Vec::new();
    push_sol(&mut out, lamports);

    String::from_utf8(out).unwrap_or_default()
}

/// [`sol`] at the end of `out`.
pub(crate) fn push_sol(out: &mut Vec<u8>, lamports: u64) {
    push_amount(out, u128::from(lamports), Some(NATIVE_MINT_DECIMALS));
}

/// Program recipes rebuild instructions. External builders permit only program and guarantee checks.
/// An intent that the chain checks fully, guarantees and rebuilt instructions, states nothing, so
/// the line shows only when a check is weaker. A nested intent states its checks even when they are
/// full. They run in a later transaction, and a stored message of another form has none
/// ([`crate::unchecked_message_text`]), so the text says which one it is.
#[inline]
fn checked_text(implementation: Implementation<'_>, place: Place) -> Result<String, RenderError> {
    let url = || printable(implementation.url()?);
    let (builder, rebuilt) = match implementation.recipe()? {
        RecipeKind::Static | RecipeKind::Program => (String::new(), true),
        RecipeKind::Remote => (format!("\nBuilder: {}", url()?), false),
        RecipeKind::RemoteTransaction => (format!("\nBuilder: {} (signed transaction)", url()?), false),
        RecipeKind::Shielded => ("\nBuilder: private spend".to_owned(), false),
        RecipeKind::Read | RecipeKind::RemoteOutputs => {
            return Err(RenderError::Engine(intents_engine::EngineError::ReadRecipe))
        }
    };
    let instructions = if rebuilt { "instructions" } else { "programs" };

    match rebuilt && place == Place::Top {
        true => Ok(String::new()),
        false => Ok(format!("Checked: guarantees, {instructions}{builder}")),
    }
}

/// The display name of a known network. An unknown network retains its genesis hash.
pub fn network_name(cluster: &str) -> &str {
    match cluster {
        "mainnet" => "Mainnet",
        "devnet" => "Devnet",
        "testnet" => "Testnet",
        other => other,
    }
}

/// Template values contain printable ASCII. Only the renderer can add line breaks.
pub fn printable(bytes: &[u8]) -> Result<&str, RenderError> {
    let text = core::str::from_utf8(bytes).map_err(|_| RenderError::UnsafeText)?;

    match text.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        true => Ok(text),
        false => Err(RenderError::UnsafeText),
    }
}

impl<C: Chain> Values<'_, '_, C> {
    /// The part of the intent at the top of a message. The implementation fixes the interface.
    pub fn message(&self) -> Result<MessagePart, RenderError> {
        self.part(Place::Top)
    }

    /// The part of a nested intent, whose [`MessagePart::nested_text`] an outer message prints.
    pub fn nested_part(&self) -> Result<MessagePart, RenderError> {
        self.part(Place::Nested)
    }

    /// The implementation line of [`Self::message`]: the id text as `publish` checked it. A version
    /// account has one writer, `publish`, which writes it once after the document parses.
    pub fn implementation_line(&self) -> Result<&[u8], RenderError> {
        Ok(self.recipe.implementation().id_text()?)
    }

    /// [`MessagePart::body`] of [`Self::message`], at the end of `out`.
    pub fn body_into(&self, out: &mut Vec<u8>) -> Result<(), RenderError> {
        let implementation = self.recipe.implementation();
        let message = implementation.message()?;
        self.check_chained_printed(message)?;
        self.render_into(message, Column::Message, out)?;
        push_details(checked_text(*implementation, Place::Top)?.as_bytes(), out);

        Ok(())
    }

    /// [`MessagePart::nested_text`] of [`Self::nested_part`], at the end of `out`. Each section starts
    /// a line, and an empty one has no line.
    pub fn nested_into(&self, out: &mut Vec<u8>) -> Result<(), RenderError> {
        let implementation = self.recipe.implementation();
        let message = implementation.message()?;
        self.check_chained_printed(message)?;
        out.extend_from_slice(self.implementation_line()?);

        let outcome = out.len();
        out.push(b'\n');
        self.render_into(message, Column::Message, out)?;
        if out.len() == outcome.saturating_add(1) {
            out.truncate(outcome);
        }

        let details = checked_text(*implementation, Place::Nested)?;
        if !details.is_empty() {
            out.push(b'\n');
            out.extend_from_slice(details.as_bytes());
        }

        Ok(())
    }

    /// The id line is the implementation's id text, which `publish` checked against the organization.
    fn part(&self, place: Place) -> Result<MessagePart, RenderError> {
        let implementation = self.recipe.implementation();
        let message = implementation.message()?;
        self.check_chained_printed(message)?;

        let outcome = self.render(message, Column::Message)?;
        let checks = checked_text(*implementation, place)?;

        Ok(MessagePart {
            implementation: printable(self.implementation_line()?)?.to_owned(),
            outcome,
            details: checks,
            #[cfg(not(target_os = "solana"))]
            payers: PayerNames::default(),
        })
    }

    /// The part of a transaction's text, with the payers that its `Rent:` and `Fee:` lines name.
    #[cfg(not(target_os = "solana"))]
    pub fn transaction_part(&self) -> Result<MessagePart, RenderError> {
        let payers = self.recipe.payers();
        let payers = PayerNames { fee: self.payer_name(payers.fee)?, rent: self.payer_name(payers.rent)? };

        Ok(MessagePart { payers, ..self.message()? })
    }

    /// `payer` as the text names it, or `None` when it is the intent's one signer input.
    #[cfg(not(target_os = "solana"))]
    fn payer_name(&self, payer: &Address) -> Result<Option<String>, RenderError> {
        let signers = self.recipe.present_signers()?.map(|signer| signer.map(|signer| signer.address));
        let signers = signers.collect::<Result<Vec<Address>, _>>()?;

        if signers.iter().all(|signer| signer == payer) && !signers.is_empty() {
            return Ok(None);
        }

        Ok(Some(self.named(payer, Column::Message).unwrap_or_else(|| crate::base58(payer))))
    }
}
