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
