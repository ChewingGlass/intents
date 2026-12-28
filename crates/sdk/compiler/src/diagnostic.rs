//! Findings, and the text that shows them. A finding names the JSON pointer of the value that it is
//! about. `Report::render` turns the pointer into a file, a line, a column, and a caret under the
//! value, in the style of `rustc`.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::spans::{Span, SpanIndex};

/// A stable name for each kind of finding. Tools and tests match on the name, not on the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    InvalidJson,
    UnknownKey,
    MissingKey,
    WrongType,
    InvalidValue,
    UnknownReference,
    ReferenceNotAllowed,
    BadTemplate,
    UnknownEncoding,
    EncodingMismatch,
    UnknownPublisher,
    UnknownInterface,
    InterfaceFailed,
    UnknownImplementation,
    VersionMismatch,
    DuplicateName,
    LaterAccount,
    BuilderAccountWritable,
    BuilderAccountSigner,
    BuilderAccountPayer,
    StatedPayer,
    /// A `result` account that is not the one writable PDA `["result", {payers.rent}]` of a builder's call.
    ResultAccount,
    LimitExceeded,
    PathMismatch,
    DuplicateVersion,
    IncompatibleVersion,
    UnprintedWritableInput,
    UnprintedInput,
    AmbiguousTemplate,
    NotInjective,
    MissingReadBinding,
    AppliesWithoutMessage,
    RawText,
    UnresolvedUnit,
    UnrankedBound,
    AmbiguousVerb,
    FillerCollision,
    MissingExamples,
    WrongExample,
    UnstatedSettlement,
    StaleUxBaseline,
    UnboundedBuilder,
    /// A direct implementation whose recipe is neither static nor a builder's.
    DirectRecipe,
    /// A listed instruction calls a program that the account table does not name.
    UnnamedProgram,
    /// A key of a program file names nothing in the IDL, or an account or field has no value.
    UnresolvedSlot,
    /// An IDL construct has no static form.
    NoStaticForm,
    /// A message is the `TODO:` stub that `intents init` wrote.
    StubMessage,
    /// A snapshot or a locked version differs from what the sources compile to.
    StaleSnapshot,
    /// The restrictions of an implementation were reviewed longer ago than `lint` accepts.
    StaleReview,
    Internal,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidJson => "invalidJson",
            Self::UnknownKey => "unknownKey",
            Self::MissingKey => "missingKey",
            Self::WrongType => "wrongType",
            Self::InvalidValue => "invalidValue",
            Self::UnknownReference => "unknownReference",
            Self::ReferenceNotAllowed => "referenceNotAllowed",
            Self::BadTemplate => "badTemplate",
            Self::UnknownEncoding => "unknownEncoding",
            Self::EncodingMismatch => "encodingMismatch",
            Self::UnknownPublisher => "unknownPublisher",
            Self::UnknownInterface => "unknownInterface",
            Self::InterfaceFailed => "interfaceFailed",
            Self::UnknownImplementation => "unknownImplementation",
            Self::VersionMismatch => "versionMismatch",
            Self::DuplicateName => "duplicateName",
            Self::LaterAccount => "laterAccount",
            Self::BuilderAccountWritable => "builderAccountWritable",
            Self::BuilderAccountSigner => "builderAccountSigner",
            Self::BuilderAccountPayer => "builderAccountPayer",
            Self::StatedPayer => "statedPayer",
            Self::ResultAccount => "resultAccount",
            Self::LimitExceeded => "limitExceeded",
            Self::PathMismatch => "pathMismatch",
            Self::DuplicateVersion => "duplicateVersion",
            Self::IncompatibleVersion => "incompatibleVersion",
            Self::UnprintedWritableInput => "unprintedWritableInput",
            Self::UnprintedInput => "unprintedInput",
            Self::AmbiguousTemplate => "ambiguousTemplate",
            Self::NotInjective => "notInjective",
            Self::MissingReadBinding => "missingReadBinding",
            Self::AppliesWithoutMessage => "appliesWithoutMessage",
            Self::RawText => "rawText",
            Self::UnresolvedUnit => "unresolvedUnit",
            Self::UnrankedBound => "unrankedBound",
            Self::AmbiguousVerb => "ambiguousVerb",
            Self::FillerCollision => "fillerCollision",
            Self::MissingExamples => "missingExamples",
            Self::WrongExample => "wrongExample",
            Self::UnstatedSettlement => "unstatedSettlement",
            Self::StaleUxBaseline => "staleUxBaseline",
            Self::UnboundedBuilder => "unboundedBuilder",
            Self::DirectRecipe => "directRecipe",
            Self::UnnamedProgram => "unnamedProgram",
            Self::UnresolvedSlot => "unresolvedSlot",
            Self::NoStaticForm => "noStaticForm",
            Self::StubMessage => "stubMessage",
            Self::StaleSnapshot => "staleSnapshot",
            Self::StaleReview => "staleReview",
            Self::Internal => "internal",
        }
    }
}

/// An error blocks `lint` and a publish. A warning asks a reviewer to look before approving, and
/// blocks nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// Whether a finding is about a value or about the key that holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Value,
    Key,
}

/// A static recipe feature that the engine does not have. Design section 2.6 numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Feature {
    BigEndianIntegers,
    SizePrefixes,
    FixedSizes,
    AccountBump,
    ScalarApplies,
    DisplayKinds,
    FixedBytesInput,
}

impl Feature {
    pub fn id(self) -> &'static str {
        match self {
            Self::BigEndianIntegers => "F1",
            Self::SizePrefixes => "F2",
            Self::FixedSizes => "F3",
            Self::AccountBump => "F4",
            Self::ScalarApplies => "F5",
            Self::DisplayKinds => "F6",
            Self::FixedBytesInput => "F7",
        }
    }
}

/// Where the author fixes a finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Remedy {
    /// A change to a key of the JSON, which the text names.
    Json(&'static str),
    /// A change to the text of the IDL, which the text names.
    Tree(&'static str),
    /// A builder program. No static recipe expresses the construct.
    Builder,
    /// A static recipe feature that the engine does not have.
    Feature(Feature),
}

impl Remedy {
    pub fn text(self) -> String {
        match self {
            Self::Json(text) | Self::Tree(text) => text.to_owned(),
            Self::Builder => "add a \"builder\"".to_owned(),
            Self::Feature(feature) => format!("add a \"builder\"; static feature {} would express it", feature.id()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: Code,
    pub pointer: String,
    pub part: Part,
    pub message: String,
    pub help: Option<String>,
    pub remedy: Option<Remedy>,
    pub elsewhere: Option<Box<Elsewhere>>,
}

/// Where a finding sits beyond the pointer in the report's own file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Elsewhere {
    /// The file of the pointer, such as an included file.
    pub file: Option<PathBuf>,
    /// The IDL node that the finding is about, such as `[instructionNode]close.data.amount`.
    pub node: Option<String>,
}

impl Diagnostic {
    pub fn new(code: Code, pointer: &str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            pointer: pointer.to_owned(),
            part: Part::Value,
            message: message.into(),
            help: None,
            remedy: None,
            elsewhere: None,
        }
    }

    pub fn warning(mut self) -> Self {
        self.severity = Severity::Warning;
        self
    }

    pub fn at_key(mut self) -> Self {
        self.part = Part::Key;
        self
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn remedy(mut self, remedy: Remedy) -> Self {
        self.remedy = Some(remedy);
        self
    }

    pub fn at_node(mut self, node: impl Into<String>) -> Self {
        self.elsewhere.get_or_insert_default().node = Some(node.into());
        self
    }

    /// The finding in `file`, unless it already names a file.
    pub fn in_file(mut self, file: Option<PathBuf>) -> Self {
        if self.file().is_none() && file.is_some() {
            self.elsewhere.get_or_insert_default().file = file;
        }

        self
    }

    pub fn file(&self) -> Option<&std::path::Path> {
        self.elsewhere.as_ref()?.file.as_deref()
    }

    pub fn idl_node(&self) -> Option<&str> {
        self.elsewhere.as_ref()?.node.as_deref()
    }

    /// The remedy's text, or else the help.
    pub fn help_text(&self) -> Option<String> {
        self.remedy.map(Remedy::text).or_else(|| self.help.clone())
    }
}

/// The findings for one file. A `serde_json` syntax error has no pointer, so it keeps its own line
/// and column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub diagnostics: Vec<Diagnostic>,
    pub syntax: Option<SyntaxError>,
}

/// A line and a column, both from 1. The column counts characters, not bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub line: usize,
    pub column: usize,
}

/// A finding, and where its value starts. A pointer that names nothing in the file has no location.
#[derive(Clone, Copy, Debug)]
pub struct Located<'r> {
    pub diagnostic: &'r Diagnostic,
    pub location: Option<Location>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl Report {
    pub fn is_empty(&self) -> bool {
        self.diagnostics.is_empty() && self.syntax.is_none()
    }

    /// Whether a finding blocks: a syntax error, or a diagnostic that is not a warning.
    pub fn blocks(&self) -> bool {
        self.syntax.is_some() || self.diagnostics.iter().any(|diagnostic| diagnostic.severity == Severity::Error)
    }

    pub fn codes(&self) -> Vec<Code> {
        self.diagnostics.iter().map(|diagnostic| diagnostic.code).collect()
    }

    pub fn render(&self, path: &str, text: &str) -> String {
        let index = SpanIndex::build(text);
        let mut out = String::new();

        if let Some(syntax) = &self.syntax {
            let _ = writeln!(out, "error[{}]: {}", Code::InvalidJson.as_str(), syntax.message);
            let _ = writeln!(out, "  --> {path}:{}:{}", syntax.line, syntax.column);
        }

        for diagnostic in &self.diagnostics {
            match diagnostic.file() {
                Some(file) => {
                    let text = std::fs::read_to_string(file).unwrap_or_default();
                    render_one(&mut out, diagnostic, &file.display().to_string(), &text, &SpanIndex::build(&text));
                }
                None => render_one(&mut out, diagnostic, path, text, &index),
            }
        }

        out
    }

    pub fn located(&self, text: &str) -> Vec<Located<'_>> {
        let index = SpanIndex::build(text);

        self.diagnostics
            .iter()
            .map(|diagnostic| Located {
                diagnostic,
                location: span_of(diagnostic, &index).map(|span| location(text, span.start)),
            })
            .collect()
    }
}

fn span_of(diagnostic: &Diagnostic, index: &SpanIndex) -> Option<Span> {
    match diagnostic.part {
        Part::Value => index.value(&diagnostic.pointer),
        Part::Key => index.key(&diagnostic.pointer).or_else(|| index.value(&diagnostic.pointer)),
    }
}

fn location(text: &str, offset: usize) -> Location {
    let before = text.get(..offset).unwrap_or_default();
    let line_start = before.rfind('\n').map_or(0, |at| at.saturating_add(1));

    Location {
        line: before.matches('\n').count().saturating_add(1),
        column: before.get(line_start..).unwrap_or_default().chars().count().saturating_add(1),
    }
}

fn render_one(out: &mut String, diagnostic: &Diagnostic, path: &str, text: &str, index: &SpanIndex) {
    let span = span_of(diagnostic, index);

    let severity = diagnostic.severity.as_str();
    let _ = writeln!(out, "{severity}[{}]: {}", diagnostic.code.as_str(), diagnostic.message);

    match span {
        Some(span) => render_snippet(out, path, text, span),
        None => {
            let _ = writeln!(out, "  --> {path}");
        }
    }

    let pointer = if diagnostic.pointer.is_empty() { "/" } else { diagnostic.pointer.as_str() };
    let _ = writeln!(out, "   = at {pointer}");

    if let Some(node) = diagnostic.idl_node() {
        let _ = writeln!(out, "   = idl: {node}");
    }

    if let Some(help) = diagnostic.help_text() {
        let _ = writeln!(out, "   = help: {help}");
    }

    out.push('\n');
}

/// Shows the first line of the span, with carets under the part of it on that line.
fn render_snippet(out: &mut String, path: &str, text: &str, span: Span) {
    let Location { line: line_number, column } = location(text, span.start);
    let line_start = text.get(..span.start).unwrap_or_default().rfind('\n').map_or(0, |at| at.saturating_add(1));

    let line = text.get(line_start..).unwrap_or_default().lines().next().unwrap_or_default();
    let on_line = text.get(span.start..span.end).unwrap_or_default().lines().next().unwrap_or_default();
    let gutter = " ".repeat(line_number.to_string().len());

    let _ = writeln!(out, "  --> {path}:{line_number}:{column}");
    let _ = writeln!(out, "{gutter} |");
    let _ = writeln!(out, "{line_number} | {line}");
    let _ = writeln!(
        out,
        "{gutter} | {}{}",
        " ".repeat(column.saturating_sub(1)),
        "^".repeat(on_line.chars().count().max(1))
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_the_line_and_a_caret_under_the_value() {
        let text = "{\n  \"inputs\": [\n    { \"name\": \"from\", \"type\": \"adress\" }\n  ]\n}";
        let report = Report {
            diagnostics: vec![Diagnostic::new(Code::InvalidValue, "/inputs/0/type", "`adress` is not a value type")
                .help("did you mean `address`?")],
            syntax: None,
        };

        let rendered = report.render("token.transfer/1.0.0.json", text);

        assert_eq!(
            rendered,
            "error[invalidValue]: `adress` is not a value type\n  --> token.transfer/1.0.0.json:3:31\n  |\n3 |     { \"name\": \"from\", \"type\": \"adress\" }\n  |                               ^^^^^^^^\n   = at /inputs/0/type\n   = help: did you mean `address`?\n\n"
        );
    }
}
