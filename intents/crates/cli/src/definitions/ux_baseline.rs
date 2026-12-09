//! The level of the UX lint (`sdp_intents_compiler::ux_findings`). A UX finding blocks `lint`,
//! `plan` and `apply`, unless `ux-baseline.json` at the root holds it. The baseline names the
//! findings of documents that the registry published before the UX rules, as
//! `{ "<id>@<version>": ["<code>", ...] }`.
//!
//! The registry refuses another document at a published version, so a new document and a new
//! version always meet every rule. An entry that no longer matches a finding is a finding too, so
//! the baseline only gets smaller. A tree without the file holds nothing, so every rule blocks it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value;

use sdp_intents_compiler::diagnostic::{Code, Diagnostic, Report};
use sdp_intents_compiler::ux_findings;

use crate::lint::FileReport;
use crate::tree::{Tree, UxBaselineFile};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UxLevel {
    /// The baseline holds its findings.
    Baseline,
    /// Every UX finding blocks.
    All,
}

/// The UX findings that block, and how many the baseline holds.
pub struct UxReports<'t> {
    pub reports: Vec<FileReport<'t>>,
    pub held: usize,
}

fn read_baseline(file: &UxBaselineFile) -> Result<BTreeMap<String, Vec<String>>, Report> {
    let invalid =
        |message: String| Report { diagnostics: vec![Diagnostic::new(Code::InvalidValue, "", message)], syntax: None };
    let value: Value = serde_json::from_str(&file.text).map_err(|error| invalid(error.to_string()))?;
    let object = value.as_object().ok_or_else(|| invalid("the baseline is an object".to_owned()))?;

    object
        .iter()
        .map(|(key, codes)| {
            let codes = codes.as_array().map(|codes| codes.iter().map(Value::as_str).collect::<Option<Vec<_>>>());
            let codes = codes.flatten().ok_or_else(|| invalid(format!("`{key}` holds a list of codes")))?;

            Ok((key.clone(), codes.into_iter().map(str::to_owned).collect()))
        })
        .collect()
}

/// `<id>@<version>` of a definition's JSON.
fn document_key(text: &str) -> Option<String> {
    let value = serde_json::from_str::<Value>(text).ok()?;
    let field = |key: &str| value.get(key).and_then(Value::as_str);

    Some(format!("{}@{}", field("id")?, field("version")?))
}

fn pointer_part(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// The UX findings of each definition that compiled. `failed` names the files that did not.
pub fn ux_reports<'t>(tree: &'t Tree, failed: &[PathBuf], level: UxLevel) -> UxReports<'t> {
    let texts: Vec<&str> = tree.definitions.iter().map(|definition| definition.text.as_str()).collect();
    let baseline = match (&tree.ux_baseline, level) {
        (Some(file), UxLevel::Baseline) => read_baseline(file),
        (Some(_) | None, UxLevel::Baseline | UxLevel::All) => Ok(BTreeMap::new()),
    };
    let held_codes = baseline.as_ref().ok();

    let mut reports = Vec::new();
    let mut found: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut held = 0usize;

    for (definition, findings) in tree.definitions.iter().zip(ux_findings(&texts)) {
        let key = document_key(&definition.text).unwrap_or_default();

        // A document that does not compile shows no UX finding, so its entry is not stale yet.
        if failed.contains(&definition.path) {
            let codes = held_codes.and_then(|baseline| baseline.get(&key)).into_iter().flatten();
            found.entry(key).or_default().extend(codes.map(String::as_str));
            continue;
        }

        if findings.is_empty() {
            continue;
        }

        let allowed = held_codes.and_then(|baseline| baseline.get(&key));
        let (kept, blocking): (Vec<Diagnostic>, Vec<Diagnostic>) = findings
            .into_iter()
            .partition(|finding| allowed.is_some_and(|codes| codes.iter().any(|code| code == finding.code.as_str())));

        held = held.saturating_add(kept.len());
        found.entry(key).or_default().extend(kept.iter().map(|finding| finding.code.as_str()));

        if !blocking.is_empty() {
            let report = Report { diagnostics: blocking, syntax: None };
            reports.push(FileReport { path: &definition.path, text: &definition.text, report });
        }
    }

    if let Some(file) = &tree.ux_baseline {
        let report = match &baseline {
            Ok(baseline) => Report { diagnostics: stale_entries(baseline, &found), syntax: None },
            Err(report) => report.clone(),
        };

        if !report.is_empty() && level == UxLevel::Baseline {
            reports.push(FileReport { path: &file.path, text: &file.text, report });
        }
    }

    UxReports { reports, held }
}

/// A finding for each code of the baseline that no document of the tree shows.
fn stale_entries(baseline: &BTreeMap<String, Vec<String>>, found: &BTreeMap<String, Vec<&str>>) -> Vec<Diagnostic> {
    baseline
        .iter()
        .flat_map(|(key, codes)| {
            let shown = found.get(key);

            codes
                .iter()
                .enumerate()
                .filter(move |(_, code)| !shown.is_some_and(|shown| shown.contains(&code.as_str())))
                .map(move |(index, code)| {
                    let pointer = format!("/{}/{index}", pointer_part(key));

                    Diagnostic::new(Code::StaleUxBaseline, &pointer, format!("`{key}` shows no `{code}` finding"))
                        .help("remove the entry: the document meets the rule, or the tree holds another version")
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Definition;

    const PATH: &str = "chewing.glass/interfaces/test/pay.json";
    const PAY: &str = r#"{ "spec": "sdp-intents@1.0", "kind": "interface", "id": "chewing.glass/test.pay", "version": "1.0.0",
        "inputs": [{ "name": "owner", "type": "address", "signer": true }], "outputs": [],
        "display": "Pay now.. or later", "postConditions": [] }"#;

    fn tree(baseline: Option<&str>) -> Tree {
        Tree {
            definitions: vec![Definition::at(PATH, PAY)],
            indexes: Vec::new(),
            organizations: Vec::new(),
            labels: Vec::new(),
            strays: Vec::new(),
            ux_baseline: baseline
                .map(|text| UxBaselineFile { path: PathBuf::from("ux-baseline.json"), text: text.to_owned() }),
            index_problems: Vec::new(),
        }
    }

    fn codes(tree: &Tree, level: UxLevel) -> Vec<Code> {
        ux_reports(tree, &[], level).reports.iter().flat_map(|report| report.report.codes()).collect()
    }

    #[test]
    fn a_ux_finding_blocks_unless_the_baseline_holds_it() {
        let held = r#"{ "chewing.glass/test.pay@1.0.0": ["rawText"] }"#;

        assert_eq!(codes(&tree(None), UxLevel::Baseline), [Code::RawText]);
        assert_eq!(codes(&tree(Some(held)), UxLevel::Baseline), []);
        assert_eq!(ux_reports(&tree(Some(held)), &[], UxLevel::Baseline).held, 1);
        assert_eq!(codes(&tree(Some(held)), UxLevel::All), [Code::RawText]);
    }

    #[test]
    fn a_new_version_and_a_fixed_finding_leave_a_stale_entry() {
        let other_version = r#"{ "chewing.glass/test.pay@0.9.0": ["rawText"] }"#;
        let fixed = r#"{ "chewing.glass/test.pay@1.0.0": ["rawText", "unresolvedUnit"] }"#;

        assert_eq!(codes(&tree(Some(other_version)), UxLevel::Baseline), [Code::RawText, Code::StaleUxBaseline]);
        assert_eq!(codes(&tree(Some(fixed)), UxLevel::Baseline), [Code::StaleUxBaseline]);
    }

    #[test]
    fn a_document_that_does_not_compile_has_no_ux_finding() {
        let failed = [PathBuf::from(PATH)];

        assert!(ux_reports(&tree(None), &failed, UxLevel::Baseline).reports.is_empty());
    }
}
