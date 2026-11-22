use anyhow::{Context, ensure};
use routeguard_core::{
    ScanOptions, Workspace,
    models::{Diagnostic, Status},
    scan,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    fixture_id: String,
    expected_diagnostic_count: usize,
    expected_rule_codes: BTreeSet<String>,
    expected_statuses: BTreeSet<Status>,
    expected_source_locations: Vec<Expected>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Expected {
    rule_code: String,
    status: Status,
    file: String,
    line: Option<usize>,
}

impl Expected {
    fn matches(&self, actual: &Diagnostic) -> bool {
        self.rule_code == actual.rule_code
            && self.status == actual.status
            && self.file == actual.source_location.file
            && self
                .line
                .is_none_or(|line| actual.source_location.line == Some(line))
    }
}

#[derive(Default, Serialize)]
struct Counts {
    true_positives: usize,
    false_positives: usize,
    false_negatives: usize,
}

impl Counts {
    fn metrics(&self) -> serde_json::Value {
        fn ratio(n: usize, d: usize) -> Option<f64> {
            (d != 0).then(|| n as f64 / d as f64)
        }
        json!({
            "counts": self,
            "precision": ratio(self.true_positives, self.true_positives + self.false_positives),
            "recall": ratio(self.true_positives, self.true_positives + self.false_negatives),
            "f1": ratio(2 * self.true_positives, 2 * self.true_positives + self.false_positives + self.false_negatives),
        })
    }
}

pub(crate) fn run(fixtures: &Path, annotations: &Path) -> anyhow::Result<()> {
    let cases: Vec<Case> = serde_json::from_reader(std::fs::File::open(annotations)?)
        .context("invalid ground-truth dataset")?;
    ensure!(!cases.is_empty(), "ground-truth dataset is empty");
    let mut counts: BTreeMap<Status, Counts> =
        [Status::Confirmed, Status::Potential, Status::Unresolved]
            .into_iter()
            .map(|status| (status, Counts::default()))
            .collect();
    let workspace = Workspace::new(fixtures)?;
    let mut mismatches = Vec::new();
    for mut case in cases {
        let expected = &mut case.expected_source_locations;
        ensure!(
            case.expected_diagnostic_count == expected.len()
                && case.expected_rule_codes
                    == expected
                        .iter()
                        .map(|value| value.rule_code.clone())
                        .collect()
                && case.expected_statuses == expected.iter().map(|value| value.status).collect(),
            "inconsistent annotations for {}",
            case.fixture_id
        );
        // Match exact lines before file-only expectations so a wildcard cannot steal a match.
        expected.sort_by_key(|value| value.line.is_none());
        let actual = scan(&workspace, &case.fixture_id, &ScanOptions::default())?;
        let mut matched = vec![false; actual.diagnostics.len()];
        for expected in expected {
            let count = counts.entry(expected.status).or_default();
            if let Some((index, _)) = actual
                .diagnostics
                .iter()
                .enumerate()
                .find(|(index, actual)| !matched[*index] && expected.matches(actual))
            {
                matched[index] = true;
                count.true_positives += 1;
            } else {
                count.false_negatives += 1;
                mismatches.push(json!({"fixture_id":case.fixture_id,"missing":expected}));
            }
        }
        for (actual, matched) in actual.diagnostics.iter().zip(matched) {
            if !matched {
                counts.entry(actual.status).or_default().false_positives += 1;
                mismatches.push(json!({"fixture_id":case.fixture_id,"unexpected":actual}));
            }
        }
    }
    let metrics: BTreeMap<_, _> = counts
        .iter()
        .map(|(status, counts)| (status, counts.metrics()))
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"metrics": metrics, "mismatches": mismatches}))?
    );
    ensure!(
        mismatches.is_empty(),
        "fixture diagnostics differ from ground truth"
    );
    Ok(())
}
