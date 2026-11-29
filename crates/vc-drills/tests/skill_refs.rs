//! The coaching skill (`skill/vocal-coach/`) must describe what the app actually has: every drill
//! and catalog cue, no cue ids that do not exist, and an example plan the app accepts.

use std::collections::BTreeSet;
use std::path::Path;
use vc_drills::{Catalog, plan};

fn read(rel: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skill/vocal-coach").join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Cue ids written as `pitch-…`, `siren-…` or `probe-…` in backticks.
fn cue_ids_in(text: &str) -> BTreeSet<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .filter(|s| {
            ((s.starts_with("pitch-") || s.starts_with("siren-")) && s.matches('-').count() >= 2
                || s.starts_with("probe-") && s.matches('-').count() >= 1)
                && s.chars().all(|c| c.is_ascii_lowercase() || c == '-')
        })
        .map(str::to_string)
        .collect()
}

#[test]
fn the_cue_reference_lists_exactly_the_catalog() {
    let catalog: BTreeSet<String> = Catalog::builtin().cues.into_iter().map(|c| c.id).collect();
    let listed = cue_ids_in(&read("references/cues.md"));
    assert_eq!(listed, catalog, "regenerate the catalog tables in references/cues.md");
}

#[test]
fn cue_ids_named_anywhere_in_the_skill_exist() {
    let catalog: BTreeSet<String> = Catalog::builtin().cues.into_iter().map(|c| c.id).collect();
    for f in [
        "SKILL.md",
        "references/drills.md",
        "references/safety.md",
        "references/metrics.md",
        "references/problems.md",
    ] {
        for id in cue_ids_in(&read(f)) {
            assert!(catalog.contains(&id), "{f} names cue {id:?}, which is not in the catalog");
        }
    }
}

#[test]
fn every_drill_is_described() {
    let drills = read("references/drills.md");
    for d in vc_drills::def::builtin() {
        assert!(drills.contains(&format!("`{}`", d.id)), "references/drills.md does not describe {}", d.id);
    }
}

#[test]
fn the_example_plan_is_valid() {
    let p = plan::parse(&read("references/example-plan.json")).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!p.blocks.is_empty());
}

#[test]
fn the_skill_has_its_front_matter() {
    let s = read("SKILL.md");
    let front = s.strip_prefix("---\n").and_then(|r| r.split_once("\n---\n")).map(|(f, _)| f).unwrap();
    assert!(front.lines().any(|l| l == "name: vocal-coach"), "{front}");
    let desc = front.lines().find_map(|l| l.strip_prefix("description: ")).unwrap();
    assert!(desc.len() > 50 && desc.len() <= 1024, "description length {}", desc.len());
}
