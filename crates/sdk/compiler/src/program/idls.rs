//! The IDLs of a program file. `idls` maps a name that the author picks to
//! `{"path": "<file>", "program": "<address>"}`. Every reference to an IDL item is `<idl>.<item>`,
//! such as `token.transferChecked` or `klend.Reserve`, so each lookup starts at one name.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::idl::{Idl, IdlInstruction};
use super::ProgramText;
use crate::diagnostic::{Code, Diagnostic, Remedy, Report};
use crate::envelope::parse_json;
use crate::reader::Sink;
use crate::suggest::closest;

/// The text of each IDL of a program file, by its name in `idls`.
pub type IdlTexts = BTreeMap<String, String>;

/// The texts of the IDLs that each `idls.<name>.path` names, relative to the program file.
pub fn idl_texts(program: ProgramText<'_>) -> Result<IdlTexts, Report> {
    let value = parse_json(program.text)?;
    let read = |pointer: String, relative: &str| {
        idl_path(program.path, relative)
            .and_then(|path| std::fs::read_to_string(path).map_err(|error| error.to_string()))
            .map_err(|message| Report {
                diagnostics: vec![Diagnostic::new(Code::InvalidValue, &pointer, message)],
                syntax: None,
            })
    };

    value
        .get("idls")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, idl)| Some((name, idl.get("path")?.as_str()?)))
        .map(|(name, relative)| Ok((name.clone(), read(format!("/idls/{name}/path"), relative)?)))
        .collect()
}

/// The file that `relative` names. It stays inside the definitions root after symbolic links
/// resolve. The root holds the organization folder whose `programs` folder holds the program file.
/// An IDL can be another organization's, so the rule of an include, which stays inside the program's
/// directory, is too strict here.
fn idl_path(program: Option<&Path>, relative: &str) -> Result<PathBuf, String> {
    let directory = program.and_then(Path::parent).ok_or("an IDL path needs a program file read from disk")?;
    let directory = Path::new(".").join(directory).canonicalize().map_err(|error| error.to_string())?;
    let programs = directory.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "programs"));
    let root = programs.and_then(Path::parent).and_then(Path::parent).unwrap_or(&directory);
    let resolved = directory.join(relative).canonicalize().map_err(|_| format!("`{relative}` names no file"))?;

    match Path::new(relative).is_relative() && resolved.starts_with(root) {
        true => Ok(resolved),
        false => Err(format!("`{relative}` leaves the definitions root")),
    }
}

/// An item that `<idl>.<item>` names: the IDL, its name in `idls`, and the name of the item in it.
pub(crate) struct NamedItem<'i, 'r> {
    pub idl: &'i Idl,
    pub name: &'r str,
    pub item: &'r str,
}

impl NamedItem<'_, '_> {
    /// A finding for an item that the IDL does not hold, with the nearest of `candidates`.
    pub fn not_found<'c>(&self, what: &str, candidates: impl Iterator<Item = &'c str>) -> String {
        let Self { name, item, .. } = self;
        let near = closest(item, candidates).map(|near| format!("; did you mean `{name}.{near}`?"));

        format!("the IDL `{name}` has no {what} `{name}.{item}`{}", near.unwrap_or_default())
    }
}

/// An instruction that `<idl>.<instruction>` names, and its IDL.
pub(crate) struct NamedInstruction<'i> {
    pub idl: &'i Idl,
    pub instruction: &'i IdlInstruction,
}

/// The parsed IDLs of a program file, by name.
pub(crate) struct Idls {
    named: BTreeMap<String, Idl>,
}

impl Idls {
    /// Parses each IDL, and checks it against the `program` that the program file states for it.
    pub fn parse(texts: &IdlTexts, file: &Value, sink: &mut Sink) -> Self {
        let named = texts
            .iter()
            .filter_map(|(name, text)| Some((name.clone(), parse_one(text, &format!("/idls/{name}"), file, sink)?)))
            .collect();

        Self { named }
    }

    pub fn all(&self) -> impl Iterator<Item = (&str, &Idl)> {
        self.named.iter().map(|(name, idl)| (name.as_str(), idl))
    }

    /// The IDL and the item that `<idl>.<item>` names. A finding for a reference with no IDL names
    /// the IDL that holds its first part, and `what` names the kind of item.
    pub fn split<'r>(&self, reference: &'r str, what: &str) -> Result<NamedItem<'_, 'r>, String> {
        let (name, item) = reference.split_once('.').unwrap_or(("", reference));
        if let Some(idl) = self.named.get(name) {
            return Ok(NamedItem { idl, name, item });
        }

        let first = reference.split('.').next().unwrap_or(reference);
        let holder = self.all().find(|(_, idl)| idl.names(first)).map(|(holder, _)| holder);
        let known: Vec<&str> = self.named.keys().map(String::as_str).collect();

        Err(match (holder, closest(name, known.iter().copied())) {
            (Some(holder), _) => format!("`{reference}` names no IDL; write the {what} as `{holder}.{reference}`"),
            (None, Some(near)) => {
                format!("the program file has no IDL `{name}` in `{reference}`; did you mean `{near}`?")
            }
            (None, None) => {
                format!("`{reference}` names no IDL of the program file; its IDLs are {}", known.join(", "))
            }
        })
    }

    /// The instruction that `<idl>.<instruction>` names.
    pub fn instruction(&self, reference: &str) -> Result<NamedInstruction<'_>, String> {
        let named = self.split(reference, "instruction")?;
        let instruction = named.idl.instruction(named.item).ok_or_else(|| {
            named.not_found("instruction", named.idl.instructions.iter().map(|instruction| instruction.name.as_str()))
        })?;

        Ok(NamedInstruction { idl: named.idl, instruction })
    }
}

fn parse_one(text: &str, pointer: &str, file: &Value, sink: &mut Sink) -> Option<Idl> {
    let idl = Idl::parse(text)
        .map_err(|error| {
            let diagnostic = Diagnostic::new(Code::InvalidValue, pointer, error);
            sink.push(diagnostic.remedy(Remedy::Json("give an Anchor IDL or a Codama v2 tree")));
        })
        .ok()?;
    let stated = file.pointer(&format!("{pointer}/program")).and_then(Value::as_str);

    if stated.is_some_and(|program| program != idl.program) {
        let message = format!("the IDL is of program {}", idl.program);
        let diagnostic = Diagnostic::new(Code::InvalidValue, &format!("{pointer}/program"), message);
        sink.push(diagnostic.remedy(Remedy::Json("give the IDL of this program")));
        return None;
    }

    Some(idl)
}
