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
        "references/ear.md",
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
fn every_listening_drill_and_plan_key_is_described() {
    let drills = read("references/drills.md");
    let ear = read("references/ear.md");
    for id in plan::LISTEN_DRILLS {
        assert!(drills.contains(&format!("`{id}`")), "references/drills.md does not describe {id}");
        assert!(ear.contains(&format!("`{id}`")), "references/ear.md does not name {id}");
    }
    for family in vc_drills::quiz::Family::ALL {
        assert!(ear.contains(&format!("`{}`", family.id())), "references/ear.md misses {}", family.id());
    }
    for key in plan::PARAM_KEYS {
        assert!(
            drills.contains(&format!("`params.{key}`")),
            "references/drills.md does not document params.{key}"
        );
    }
    for key in plan::BLOCK_KEYS {
        let documented = drills.contains(&format!("`{key}`")) || drills.contains(&format!("`{key}."));
        assert!(documented, "references/drills.md does not document the block key {key}");
    }
}

#[test]
fn the_ear_guide_names_real_problems_and_measures() {
    let ear = read("references/ear.md");
    let named: Vec<&str> = ["pitch-hearing", "pitch-mapping", "melody-memory", "interval-size"]
        .into_iter()
        .filter(|id| ear.contains(&format!("`{id}`")))
        .collect();
    assert_eq!(named.len(), 4, "references/ear.md names {named:?}");
    for id in named {
        assert!(plan::PROBE_PROBLEMS.contains(&id), "{id} is not a problem id");
    }
    let metrics = read("references/metrics.md");
    for key in
        ["discrimination_cents", "interval_error_cents", "notes_kept", "contour_ok", "drone_leak", "items"]
    {
        assert!(metrics.contains(&format!("`{key}`")), "references/metrics.md does not explain {key}");
    }
    let skill = read("SKILL.md");
    assert!(skill.contains("references/ear.md") && skill.contains("vcoach ear"));
}

#[test]
fn the_example_ear_plan_is_valid() {
    let p = plan::parse(&read("references/example-ear-plan.json")).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(p.blocks.iter().any(|b| b.listen.is_some()), "a listening block");
    assert!(p.blocks.iter().any(|b| b.listen.is_none()), "a sung block");
    assert!(p.blocks.iter().any(|b| b.due_items), "a due-items block");
    assert!((5.0..=15.0).contains(&p.minutes()), "{} min", p.minutes());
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
