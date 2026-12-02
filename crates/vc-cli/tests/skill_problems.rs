//! `references/problems.md` must match what `vcoach problems` reports: the same problem ids, the
//! same probes, and an example probe plan the app accepts.

use std::collections::BTreeSet;
use std::path::Path;

fn read(rel: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skill/vocal-coach").join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The first column of the catalog table, as written in backticks.
fn catalog_ids(text: &str) -> Vec<String> {
    let table = text.split("## The catalog").nth(1).unwrap().split("\n## ").next().unwrap();
    table.lines().filter(|l| l.starts_with("| `")).map(|l| l.split('`').nth(1).unwrap().to_string()).collect()
}

#[test]
fn the_catalog_lists_exactly_the_problems_vcoach_reports() {
    let ids = catalog_ids(&read("references/problems.md"));
    assert_eq!(ids, vc_log::problems::IDS, "update the catalog table in references/problems.md");
}

#[test]
fn the_probes_named_are_the_probes_that_exist() {
    let text = read("references/problems.md") + &read("references/drills.md");
    let known: BTreeSet<&str> = [
        vc_log::problems::PROBE_LIVE_LINE,
        vc_log::problems::PROBE_SPLIT_PHRASE,
        vc_log::problems::PROBE_RELAXED_FACE,
        vc_log::problems::PROBE_STRAW_SIREN,
        vc_log::problems::PROBE_IMAGINE_FIRST,
    ]
    .into();
    let table = read("references/problems.md");
    let named: BTreeSet<String> = catalog_ids(&table)
        .iter()
        .filter_map(|id| {
            let row = table.lines().find(|l| l.starts_with(&format!("| `{id}`")))?;
            row.split('|').nth(4).map(|c| c.trim().trim_matches('`').to_string())
        })
        .filter(|p| p != "none yet")
        .collect();
    for p in &named {
        assert!(
            known.contains(p.as_str()),
            "problems.md names probe {p:?}, which vcoach problems does not use"
        );
        assert!(text.contains(&format!("| `{p}` |")), "drills.md has no recipe for probe {p:?}");
    }
}

#[test]
fn the_example_probe_plan_is_valid() {
    let text = read("references/problems.md");
    let json = text.split("```json").nth(1).unwrap().split("```").next().unwrap();
    let plan = vc_drills::plan::parse(json).unwrap_or_else(|e| panic!("{e:#?}"));
    let arms: Vec<_> = plan.blocks.iter().filter_map(|b| b.probe.as_ref()).map(|p| p.arm.as_str()).collect();
    assert_eq!(arms, ["plain", "helped"]);
}

#[test]
fn the_default_style_the_skill_names_is_the_apps() {
    assert!(read("SKILL.md").contains(&format!("default {}", vc_log::styles::DEFAULT_STYLE)));
}

#[test]
fn the_phase_4_references_are_linked_and_name_what_exists() {
    let skill = read("SKILL.md");
    for r in ["references/expression.md", "references/experiments.md", "vcoach experiment status"] {
        assert!(skill.contains(r), "SKILL.md does not mention {r}");
    }
    let expression = read("references/expression.md");
    for pair in vc_drills::def::ContrastPair::ALL {
        assert!(
            expression.contains(&format!("`{}`", pair.as_str())),
            "expression.md misses {}",
            pair.as_str()
        );
    }
    for id in ["flat-dynamics", "late-vibrato"] {
        assert!(expression.contains(&format!("`{id}`")), "expression.md misses {id}");
    }
    let experiments = read("references/experiments.md");
    for (m, ..) in vc_log::experiment::MEASURES {
        assert!(experiments.contains(&format!("`{m}`")), "experiments.md does not list the measure {m}");
    }
}

#[test]
fn the_example_experiment_starts_and_each_condition_makes_a_valid_block() {
    let mut e: vc_log::experiment::Experiment =
        serde_json::from_str(&read("references/example-experiment.json")).expect("an experiment");
    e.started_on = Some("2026-12-03".into());
    assert!(e.problems().is_empty(), "{:?}", e.problems());
    let start: jiff::civil::Date = "2026-12-03".parse().unwrap();
    for day in 0..e.days {
        let date = start.checked_add(jiff::Span::new().days(i64::from(day))).unwrap();
        let mut plan = serde_json::json!({
            "schema_version": 1, "plan_id": "x", "written_by": "test", "written_at": "2026-12-03T00:00:00+00:00",
            "focus": "x", "blocks": [{"drill_id": e.drill_id, "experiment": e.id}]
        });
        vc_log::experiment::apply(&mut plan, std::slice::from_ref(&e), date);
        let p = vc_drills::plan::parse(&plan.to_string()).unwrap_or_else(|err| panic!("day {day}: {err:?}"));
        assert!(p.blocks.iter().all(|b| b.experiment.as_ref().is_some_and(|x| x.condition.is_some())));
    }
}
