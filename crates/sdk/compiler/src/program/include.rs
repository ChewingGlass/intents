//! Reads the entries of a map in a program file or an interface group file, with each include read.
//!
//! An entry can be `{"include": "<path>"}`, which reads the entry or a list of entries from that
//! file. A map can hold `"include": "<directory>/"`, which reads each `*.json` file directly in the
//! directory as the entry of the key that is the file name without `.json`. A path is relative to the
//! file that holds it, and it must stay inside the program's directory after symbolic links resolve.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::diagnostic::{Code, Diagnostic, Remedy};
use crate::reader::Sink;

/// Where a value is written: the file, which is `None` for a text with no path, and the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub file: Option<PathBuf>,
    pub pointer: String,
}

impl Origin {
    pub fn child(&self, key: &str) -> Self {
        Self { file: self.file.clone(), pointer: format!("{}/{key}", self.pointer) }
    }

    pub fn diagnostic(&self, code: Code, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(code, &self.pointer, message).in_file(self.file.clone())
    }

    fn named(&self) -> String {
        self.file.as_deref().map_or_else(|| "the program file".to_owned(), |file| file.display().to_string())
    }
}

/// One object of a map, with the key that holds it.
pub(crate) struct RawEntry {
    pub key: String,
    pub object: Map<String, Value>,
    pub origin: Origin,
}

pub(crate) struct Includes<'s> {
    /// The program's directory, with links resolved. `None` refuses every include.
    root: Option<PathBuf>,
    sink: &'s mut Sink,
}

impl<'s> Includes<'s> {
    pub fn new(program_file: Option<&Path>, sink: &'s mut Sink) -> Self {
        let root = program_file.and_then(Path::parent).and_then(|directory| directory.canonicalize().ok());

        Self { root, sink }
    }

    /// The objects of every entry of `map`, in the order of the map, then of each directory file.
    pub fn entries(&mut self, map: &Value, origin: &Origin) -> Vec<RawEntry> {
        let Some(object) = map.as_object() else {
            self.sink.push(origin.diagnostic(Code::WrongType, "expected an object"));
            return Vec::new();
        };

        let inline = object
            .iter()
            .filter(|(key, _)| key.as_str() != "include")
            .map(|(key, value)| (key.clone(), value.clone(), origin.child(key)));
        let from_directory = match object.get("include") {
            Some(path) => self.directory(path, &origin.child("include")),
            None => Vec::new(),
        };
        let keyed: Vec<(String, Value, Origin)> = inline.chain(from_directory).collect();

        let unique: Vec<&(String, Value, Origin)> = keyed
            .iter()
            .enumerate()
            .filter(|(at, (key, _, origin))| !self.is_duplicate(keyed.get(..*at).unwrap_or_default(), key, origin))
            .map(|(_, entry)| entry)
            .collect();

        unique
            .into_iter()
            .flat_map(|(key, value, origin)| {
                self.objects(value, origin, &mut Vec::new())
                    .into_iter()
                    .map(|(object, origin)| RawEntry { key: key.clone(), object, origin })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn is_duplicate(&mut self, before: &[(String, Value, Origin)], key: &str, origin: &Origin) -> bool {
        let Some((_, _, first)) = before.iter().find(|(other, _, _)| other == key) else { return false };

        let message = format!("`{key}` is also written in {} at {}", first.named(), first.pointer);
        self.sink.push(origin.diagnostic(Code::DuplicateName, message).remedy(Remedy::Json("keep one of the two")));

        true
    }

    /// The entries of each `*.json` file directly in the directory, keyed by the file name.
    fn directory(&mut self, path: &Value, origin: &Origin) -> Vec<(String, Value, Origin)> {
        let Some(directory) = self.path(path, origin) else { return Vec::new() };
        let Ok(read) = std::fs::read_dir(&directory) else {
            self.sink.push(origin.diagnostic(Code::InvalidValue, "the include is not a directory"));
            return Vec::new();
        };

        let mut files: Vec<PathBuf> = read
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|file| file.extension().is_some_and(|extension| extension == "json"))
            .collect();
        files.sort();

        files
            .into_iter()
            .filter_map(|file| {
                let key = file.file_stem()?.to_str()?.to_owned();
                let value = self.parse(&file, origin)?;
                Some((key, value, Origin { file: Some(file), pointer: String::new() }))
            })
            .collect()
    }

    /// The objects that one entry holds: itself, each object of a list, or what an include holds.
    fn objects(
        &mut self,
        value: &Value,
        origin: &Origin,
        stack: &mut Vec<PathBuf>,
    ) -> Vec<(Map<String, Value>, Origin)> {
        match value {
            Value::Array(list) => list
                .iter()
                .enumerate()
                .flat_map(|(at, value)| self.objects(value, &origin.child(&at.to_string()), stack))
                .collect(),
            Value::Object(object) if object.contains_key("include") => self.included(object, origin, stack),
            Value::Object(object) => vec![(object.clone(), origin.clone())],
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                self.sink.push(origin.diagnostic(Code::WrongType, "expected an object or a list of objects"));
                Vec::new()
            }
        }
    }

    fn included(
        &mut self,
        object: &Map<String, Value>,
        origin: &Origin,
        stack: &mut Vec<PathBuf>,
    ) -> Vec<(Map<String, Value>, Origin)> {
        if object.len() > 1 {
            self.sink.push(origin.diagnostic(Code::UnknownKey, "an include holds only the key `include`"));
            return Vec::new();
        }

        let include = origin.child("include");
        let Some(file) = object.get("include").and_then(|path| self.path(path, &include)) else { return Vec::new() };

        if stack.contains(&file) {
            let message = format!("the include of {} forms a cycle", file.display());
            self.sink.push(include.diagnostic(Code::InvalidValue, message));
            return Vec::new();
        }

        let Some(value) = self.parse(&file, &include) else { return Vec::new() };
        stack.push(file.clone());
        let objects = self.objects(&value, &Origin { file: Some(file), pointer: String::new() }, stack);
        stack.pop();

        objects
    }

    /// The path that an include names, after the checks that keep it inside the program's directory.
    fn path(&mut self, path: &Value, origin: &Origin) -> Option<PathBuf> {
        let refuse = |sink: &mut Sink, message: &str| {
            sink.push(origin.diagnostic(Code::InvalidValue, message));
            None
        };

        let (Some(root), Some(relative)) = (&self.root, path.as_str()) else {
            return refuse(self.sink, "an include needs a relative path, in a program file read from disk");
        };

        let base = origin.file.as_deref().and_then(Path::parent).unwrap_or(root);
        let Ok(resolved) = base.join(relative).canonicalize() else {
            return refuse(self.sink, &format!("`{relative}` names no file"));
        };

        match Path::new(relative).is_relative() && resolved.starts_with(root) {
            true => Some(resolved),
            false => refuse(self.sink, &format!("`{relative}` leaves the program's directory")),
        }
    }

    fn parse(&mut self, file: &Path, origin: &Origin) -> Option<Value> {
        let parsed = std::fs::read_to_string(file)
            .map_err(|error| error.to_string())
            .and_then(|text| serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display())));

        parsed.map_err(|error| self.sink.push(origin.diagnostic(Code::InvalidJson, error))).ok()
    }
}
