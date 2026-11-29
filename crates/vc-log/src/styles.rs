//! Singing style profiles (P2-13): what counts as a problem depends on the style. Read from
//! `data/styles.toml`, compiled in.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The style used when none is set.
pub const DEFAULT_STYLE: &str = "pop";

const STYLES_TOML: &str = include_str!("../../../data/styles.toml");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub description: String,
    /// "f0", "2f0" or "speech": what F1 usually does on high notes.
    pub resonance: String,
    /// "expected", "optional" or "rare".
    pub vibrato: String,
    pub vibrato_extent_cents: [f64; 2],
    pub pitch_tolerance_cents: f64,
    pub scoop_tolerance_cents: f64,
    pub max_h1_h2_db: f64,
    pub loud_high_notes: bool,
}

#[derive(Deserialize)]
struct File {
    style: Vec<Style>,
}

/// Parses and checks a styles file.
pub fn parse(text: &str) -> Result<Vec<Style>, String> {
    let f: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut seen = Vec::new();
    for s in &f.style {
        if seen.contains(&s.id.as_str()) {
            return Err(format!("style {:?} appears twice", s.id));
        }
        seen.push(&s.id);
        if !["f0", "2f0", "speech"].contains(&s.resonance.as_str()) {
            return Err(format!("style {:?}: resonance {:?} is not f0, 2f0 or speech", s.id, s.resonance));
        }
        if !["expected", "optional", "rare"].contains(&s.vibrato.as_str()) {
            return Err(format!(
                "style {:?}: vibrato {:?} is not expected, optional or rare",
                s.id, s.vibrato
            ));
        }
        let [lo, hi] = s.vibrato_extent_cents;
        if !(0.0 < lo && lo < hi) || s.pitch_tolerance_cents <= 0.0 || s.scoop_tolerance_cents <= 0.0 {
            return Err(format!("style {:?}: tolerances must be positive (and the extent low < high)", s.id));
        }
    }
    if !seen.contains(&DEFAULT_STYLE) {
        return Err(format!("the default style {DEFAULT_STYLE:?} is missing"));
    }
    Ok(f.style)
}

/// Every built-in style, in file order.
pub fn all() -> &'static [Style] {
    static STYLES: OnceLock<Vec<Style>> = OnceLock::new();
    STYLES.get_or_init(|| parse(STYLES_TOML).expect("data/styles.toml is checked by the tests"))
}

pub fn find(id: &str) -> Option<&'static Style> {
    all().iter().find(|s| s.id == id)
}

/// The style for a setting: the named one, else the default.
pub fn or_default(id: Option<&str>) -> &'static Style {
    id.and_then(find).unwrap_or_else(|| find(DEFAULT_STYLE).expect("the default style exists"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_styles_parse() {
        let ids: Vec<&str> = all().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["classical", "musical-theatre", "pop", "rock", "rnb"]);
        assert_eq!(or_default(None).id, "pop");
        assert_eq!(or_default(Some("nope")).id, "pop");
        assert_eq!(or_default(Some("rnb")).scoop_tolerance_cents, 150.0);
        // Classical is the strictest about scoops and breathiness.
        let c = find("classical").unwrap();
        assert!(all().iter().all(|s| s.scoop_tolerance_cents >= c.scoop_tolerance_cents));
        assert!(all().iter().all(|s| s.max_h1_h2_db >= c.max_h1_h2_db));
    }

    #[test]
    fn bad_files_are_refused() {
        let one = STYLES_TOML.split("[[style]]").nth(3).unwrap();
        assert!(parse(&format!("[[style]]{one}[[style]]{one}")).unwrap_err().contains("twice"));
        assert!(parse(&format!("[[style]]{}", one.replace("\"speech\"", "\"loud\""))).is_err());
        assert!(
            parse(&format!("[[style]]{}", one.replace("id = \"pop\"", "id = \"pop2\"")))
                .unwrap_err()
                .contains("default")
        );
    }
}
