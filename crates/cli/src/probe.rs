//! `clanka recall` and `clanka eval`: looking into what a query brings up, and
//! measuring it over a file of queries, to tune `[recall]` in config.toml
//! against a real companion. Both only read.

use anyhow::{Context, Result};
use clanka::setup::{self, Paths, SharedEmbedder};
use clanka::ui::{self, Ui};
use clanka_core::Companion;
use clanka_protocol::model::EvalReport;
use std::path::Path;

fn open(paths: &Paths, soul: &Path) -> Result<Companion> {
    setup::open(paths, soul, SharedEmbedder::load(paths)?, None)
}

/// What one query brings up, best first, with the numbers behind the order.
pub fn recall(paths: &Paths, soul: &Path, query: &str) -> Result<()> {
    let found = crate::actions::recall(&open(paths, soul)?, query)?;
    for r in &found.found {
        clanka::ui::print(&format!(
            "{:.2} relevance, {:.2} score  #{} [{}, {}] {}",
            r.relevance,
            r.score,
            r.memory.id,
            r.memory.kind.as_str(),
            r.memory.level.as_str(),
            r.memory.interpretation
        ));
    }
    clanka::ui::print(&format!(
        "{} of at most {} memories (min_relevance {}, min_score {}).",
        found.found.len(),
        found.limit,
        found.min_relevance,
        found.min_score
    ));
    Ok(())
}

/// `clanka eval`'s lines for a report: a line per case, then a line per
/// text, marked as the other status lines are where `ui` draws them
/// ([`ui::lines`]), and `ok`, `MISS` and `NOISE` where it is `None`; then the
/// totals.
fn lines(report: &EvalReport, ui: Option<Ui>) -> Vec<String> {
    let mut lines = Vec::new();
    for case in &report.cases {
        lines.push(format!("{:?}: {} recalled", case.query, case.recalled));
        for hit in &case.expected {
            let text = &hit.text;
            lines.push(match (hit.rank, ui) {
                (Some(rank), Some(ui)) => {
                    format!("  {}", ui.success(&format!("{text:?} at {rank}")))
                }
                (Some(rank), None) => format!("  ok    {text:?} at {rank}"),
                (None, Some(ui)) => ui.error(&format!("{text:?}")),
                (None, None) => format!("  MISS  {text:?}"),
            });
        }
        for hit in &case.unwanted {
            let line = format!("{:?} at {}", hit.text, hit.rank.unwrap_or_default());
            lines.push(match ui {
                Some(ui) => ui.warning(&line),
                None => format!("  NOISE {line}"),
            });
        }
    }
    lines.push(format!(
        "\n{} of {} expected memories came up (mean reciprocal rank {:.2}); {} unwanted.",
        report.found, report.expected, report.mean_rank, report.unwanted
    ));
    lines
}

/// Runs every query in a cases file and says how much of what should come up
/// did: `false` on a miss or on noise, which the exit status passes on, so a
/// script can gate on it.
pub fn eval(paths: &Paths, soul: &Path, cases: &Path) -> Result<bool> {
    let read = || format!("reading {}", cases.display());
    let text = std::fs::read_to_string(cases).with_context(read)?;
    let parsed = crate::actions::eval_cases(&text).with_context(read)?;
    let companion = open(paths, soul)?;
    let report = crate::actions::eval(&companion, &parsed, &mut |_, _| Ok(()))?;
    for line in lines(&report, ui::lines(ui::look().out)) {
        clanka::ui::print(&line);
    }
    Ok(report.passed())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{eval_cases, eval_report, score};

    #[test]
    fn a_cases_file_that_cannot_fail_is_refused() {
        for file in [
            "case = []\n",
            "[[case]]\nquery = \"the concert\"\n",
            "[[case]]\nquery = \"the concert\"\nexpect = [\" \"]\n",
            "[[case]]\nquery = 3\n",
        ] {
            assert!(eval_cases(file).is_err(), "{file}");
        }
        let fine = "[[case]]\nquery = \"the concert\"\nreject = [\"work\"]\n";
        assert!(eval_cases(fine).is_ok());
    }

    #[test]
    fn a_case_counts_what_came_up_and_where() {
        let cases = eval_cases(
            "[[case]]\nquery = \"the concert\"\nexpect = [\"LAURA\", \"dad\"]\nreject = [\"work\"]\n\
             [[case]]\nquery = \"the move\"\nexpect = [\"lisbon\"]\n",
        )
        .unwrap();
        let found = [
            "stress at work".to_owned(),
            "laura sang at the concert".to_owned(),
        ];
        let report = eval_report(vec![
            score(&cases.case[0], &found),
            score(&cases.case[1], &["moving to lisbon".to_owned()]),
        ]);
        assert_eq!((report.found, report.expected, report.unwanted), (2, 3, 1));
        // 1/2 for LAURA, 0 for dad, 1/1 for lisbon, over the three expected.
        assert!(
            (report.mean_rank - 0.5).abs() < 1e-9,
            "{}",
            report.mean_rank
        );
        assert!(!report.passed());
        // The lines `clanka eval` printed before the report was a type.
        assert_eq!(
            lines(&report, None),
            [
                "\"the concert\": 2 recalled",
                "  ok    \"LAURA\" at 2",
                "  MISS  \"dad\"",
                "  NOISE \"work\" at 1",
                "\"the move\": 1 recalled",
                "  ok    \"lisbon\" at 1",
                "\n2 of 3 expected memories came up (mean reciprocal rank 0.50); 1 unwanted.",
            ]
        );
        // On a terminal the words become the status marks, aligned as one list.
        let marks = Ui::new(
            jfalava_ui_clap::glyphs::GlyphSet::Unicode,
            ui::Paint {
                marks: true,
                color: false,
            },
        );
        assert_eq!(
            lines(&report, Some(marks))[1..4],
            ["  ✓ \"LAURA\" at 2", "  ✗ \"dad\"", "  ⚠ \"work\" at 1"]
        );
    }
}
