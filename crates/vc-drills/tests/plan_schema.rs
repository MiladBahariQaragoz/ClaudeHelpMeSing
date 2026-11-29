//! The plan schema the coaching skill gives to agents (`skill/vocal-coach/references/plan.schema.json`)
//! and the app's own plan check must agree: every plan the app accepts passes the schema, plans with
//! shape errors fail both, and the lists of drills, cue types and keys are the same.

use serde_json::{Value, json};
use std::path::Path;
use vc_drills::plan::{self, BLOCK_KEYS, CUE_KEYS, FEEDBACK_LEVELS, PARAM_KEYS, PLAN_CUE_TYPES, TOP_KEYS};

fn schema() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skill/vocal-coach/references/plan.schema.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn base() -> Value {
    json!({
        "schema_version": 1,
        "plan_id": "plan-2026-12-03",
        "written_by": "coach-skill",
        "written_at": "2026-12-02T21:00:00+01:00",
        "focus": "Open the mouth more on rising notes",
        "rationale": "Mouth opening stays flat above A3 while pitch rises (last 3 sessions).",
        "blocks": [
            {"drill_id": "siren", "reps": 3, "params": {"low": "A2", "high": "E4"},
             "cue": {"type": "imagery", "text": "Let the jaw fall like a yawn as you go up"},
             "feedback_level": "live", "note": "Warm up the top."},
            {"drill_id": "pitch-match", "reps": 10,
             "params": {"low": "C3", "high": "G4", "tolerance_cents": 30, "summary_every": 5},
             "cue": {"type": "external", "id": "pitch-external-far-wall"},
             "feedback_level": "summary"},
            {"drill_id": "pitch-match", "cue": {"type": "self-model"}},
            {"drill_id": "five-note-scale", "params": {"tolerance_cents": null}, "cue": null}
        ],
        "safety_note": null
    })
}

/// Applies `f` to a copy of the base plan.
fn with(f: impl FnOnce(&mut Value)) -> Value {
    let mut v = base();
    f(&mut v);
    v
}

#[test]
fn the_schema_and_the_app_agree() {
    let validator = jsonschema::validator_for(&schema()).expect("the schema compiles");
    let schema_ok = |v: &Value| validator.is_valid(v);
    let app_ok = |v: &Value| plan::parse(&v.to_string()).is_ok();
    assert!(schema_ok(&base()) && app_ok(&base()), "{:?}", plan::parse(&base().to_string()));

    // Shape errors: both refuse.
    let shape: Vec<(&str, Value)> = vec![
        ("no focus", with(|v| drop(v.as_object_mut().unwrap().remove("focus")))),
        ("unknown key", with(|v| v["mood"] = json!("good"))),
        ("version 2", with(|v| v["schema_version"] = json!(2))),
        ("bad id", with(|v| v["plan_id"] = json!("../x"))),
        ("bad time", with(|v| v["written_at"] = json!("tomorrow"))),
        ("empty focus", with(|v| v["focus"] = json!("  "))),
        ("no blocks", with(|v| v["blocks"] = json!([]))),
        ("13 blocks", with(|v| v["blocks"] = json!(vec![json!({"drill_id": "siren"}); 13]))),
        ("unknown drill", with(|v| v["blocks"][0]["drill_id"] = json!("yodel"))),
        ("zero reps", with(|v| v["blocks"][0]["reps"] = json!(0))),
        ("fractional reps", with(|v| v["blocks"][0]["reps"] = json!(2.5))),
        ("block key", with(|v| v["blocks"][0]["tempo"] = json!(90))),
        ("param key", with(|v| v["blocks"][0]["params"]["range"] = json!(["C3", "G4"]))),
        ("bad note", with(|v| v["blocks"][0]["params"]["low"] = json!("H2"))),
        ("low note", with(|v| v["blocks"][0]["params"]["low"] = json!("A1"))),
        ("tolerance", with(|v| v["blocks"][1]["params"]["tolerance_cents"] = json!(200))),
        ("summary every", with(|v| v["blocks"][1]["params"]["summary_every"] = json!(1))),
        ("feedback", with(|v| v["blocks"][1]["feedback_level"] = json!("blind"))),
        ("result cue", with(|v| v["blocks"][0]["cue"]["type"] = json!("result"))),
        ("cue key", with(|v| v["blocks"][0]["cue"]["why"] = json!("x"))),
        (
            "quiz answer of no family",
            with(|v| {
                v["blocks"][3] =
                    json!({"drill_id": "chord-quality", "params": {"answers": ["major", "loud"]}})
            }),
        ),
        (
            "one answer",
            with(|v| v["blocks"][3] = json!({"drill_id": "interval-names", "params": {"answers": ["P5"]}})),
        ),
        ("cue without type", with(|v| drop(v["blocks"][0]["cue"].as_object_mut().unwrap().remove("type")))),
    ];
    for (name, v) in &shape {
        assert!(!app_ok(v), "the app accepts {name}");
        assert!(!schema_ok(v), "the schema accepts {name}");
    }

    // What only the app can check: the schema lets it through, the app refuses.
    let semantic: Vec<(&str, Value)> = vec![
        ("low above high", with(|v| v["blocks"][1]["params"]["low"] = json!("A4"))),
        ("narrow siren", with(|v| v["blocks"][0]["params"] = json!({"low": "A3", "high": "C4"}))),
        ("unknown cue id", with(|v| v["blocks"][1]["cue"]["id"] = json!("pitch-nope"))),
        ("cue of another drill", with(|v| v["blocks"][1]["cue"]["id"] = json!("siren-external-arc"))),
        ("self-model on a siren", with(|v| v["blocks"][0]["cue"] = json!({"type": "self-model"}))),
        ("cue with neither text nor id", with(|v| v["blocks"][0]["cue"] = json!({"type": "imagery"}))),
        ("C#6", with(|v| v["blocks"][1]["params"]["high"] = json!("C#6"))),
        (
            "answers of another family",
            with(|v| {
                v["blocks"][3] = json!({"drill_id": "chord-quality", "params": {"answers": ["m3", "M3"]}})
            }),
        ),
        (
            "reps on the ear check",
            with(|v| v["blocks"][3] = json!({"drill_id": "pitch-discrimination", "reps": 5})),
        ),
        (
            "cue on a quiz",
            with(|v| {
                v["blocks"][3] = json!({"drill_id": "scale-degrees", "cue": {"type": "imagery", "text": "x"}})
            }),
        ),
    ];
    for (name, v) in &semantic {
        assert!(!app_ok(v), "the app accepts {name}");
    }
    let schema_misses = semantic.iter().filter(|(_, v)| schema_ok(v)).count();
    assert!(schema_misses >= 5, "the schema is stricter than expected ({schema_misses})");
}

#[test]
fn the_schema_lists_what_the_app_knows() {
    let s = schema();
    let keys = |v: &Value| -> Vec<String> {
        let mut k: Vec<String> = v["properties"].as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    let sorted = |a: &[&str]| -> Vec<String> {
        let mut k: Vec<String> = a.iter().map(|s| s.to_string()).collect();
        k.sort();
        k
    };
    assert_eq!(keys(&s), sorted(&TOP_KEYS));
    assert_eq!(keys(&s["$defs"]["block"]), sorted(&BLOCK_KEYS));
    assert_eq!(keys(&s["$defs"]["params"]), sorted(&PARAM_KEYS));
    assert_eq!(keys(&s["$defs"]["cue"]), sorted(&CUE_KEYS));
    assert_eq!(
        s["$defs"]["probe"]["properties"]["problem"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect::<Vec<_>>(),
        plan::PROBE_PROBLEMS
    );
    let enum_of = |v: &Value| -> Vec<String> {
        v["enum"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
    };
    let drills: Vec<String> = vc_drills::def::builtin()
        .into_iter()
        .map(|d| d.id)
        .chain(plan::LISTEN_DRILLS.map(String::from))
        .collect();
    let mut want = drills.clone();
    want.sort();
    let mut got = enum_of(&s["$defs"]["block"]["properties"]["drill_id"]);
    got.sort();
    assert_eq!(got, want);
    assert_eq!(
        enum_of(&s["$defs"]["block"]["properties"]["feedback_level"]),
        FEEDBACK_LEVELS.map(|f| f.as_str().to_string())
    );
    assert_eq!(
        enum_of(&s["$defs"]["cue"]["properties"]["type"]),
        PLAN_CUE_TYPES.map(|t| t.as_str().to_string())
    );
}
