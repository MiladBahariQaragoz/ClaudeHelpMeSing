//! Settings remembered between runs, in `$XDG_CONFIG_HOME/vocal-coach/settings.toml`
//! (`~/.config/vocal-coach/settings.toml` by default).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
pub struct Settings {
    /// Mic volume (fraction, 0.5 = 50%) chosen by the level check, per PipeWire node name.
    #[serde(default)]
    pub mic_volume: BTreeMap<String, f32>,
    /// Save each take's mic audio as FLAC (on by default; recordings stay on this computer).
    #[serde(default = "yes")]
    pub record_audio: bool,
    /// Last choices in the pitch-matching setup.
    #[serde(default)]
    pub pitch_match: Option<PitchMatchSettings>,
    /// The singer said the light behind them stays ("Got it" on the backlight advice): stop
    /// showing that advice. A face too dark to measure is still reported.
    #[serde(default)]
    pub backlight_ok: bool,
    /// Ask "How did it feel?" (effort, ease, tip helped) on every result card. Off by default.
    #[serde(default)]
    pub rate_takes: bool,
    /// Singing style (an id from `data/styles.toml`: classical, musical-theatre, pop, rock, rnb).
    /// Unset or unknown: pop. Logged with each session; the coach judges problems by it.
    #[serde(default)]
    pub style: Option<String>,
    /// Output (PipeWire node name) last picked with `--out`; used when `--out` is not given and
    /// that output is present. `--out default` forgets it and follows the system default again.
    #[serde(default)]
    pub output: Option<String>,
    /// Kind of tip last picked for drills ("result", "literal", "external", "imagery", "analogy").
    /// A drill without tips of that kind uses result tips.
    #[serde(default)]
    pub cue_type: Option<String>,
    /// Remove what the speakers play from the mic (the echo canceller), so a drone or reference
    /// can play while the singer sings. Unset: on for the built-in speakers, off otherwise
    /// (headphones leak nothing; Bluetooth delays vary too much).
    #[serde(default)]
    pub sing_along: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PitchMatchSettings {
    /// Note names, for example "A2".
    pub low: String,
    pub high: String,
    /// Hide the pitch line until each result (files before the feedback levels; read when
    /// `feedback` is missing).
    #[serde(default)]
    pub blind: bool,
    /// Feedback level: "live", "after-take", "summary" or "none".
    #[serde(default)]
    pub feedback: Option<String>,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mic_volume: BTreeMap::new(),
            record_audio: true,
            pitch_match: None,
            backlight_ok: false,
            rate_takes: false,
            style: None,
            output: None,
            cue_type: None,
            sing_along: None,
        }
    }
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("vocal-coach").join("settings.toml"))
    }

    /// Loads the settings; a missing or unreadable file gives the defaults.
    pub fn load() -> Self {
        let text = Self::path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        toml::from_str(&text).unwrap_or_else(|e| {
            eprintln!("vocal-coach: ignoring unreadable settings file: {e}");
            Self::default()
        })
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path().ok_or_else(|| std::io::Error::other("no home or config directory"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Write then rename, so a crash never leaves a half-written file.
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }

    /// Remembers the pitch-matching setup and saves.
    pub fn store_pitch_match(p: PitchMatchSettings) -> std::io::Result<()> {
        let mut s = Self::load();
        s.pitch_match = Some(p);
        s.save()
    }

    /// Remembers that the backlight advice is not wanted and saves.
    pub fn store_backlight_ok() -> std::io::Result<()> {
        let mut s = Self::load();
        s.backlight_ok = true;
        s.save()
    }

    /// Remembers the output picked with `--out` (`None`: follow the system default) and saves.
    pub fn store_output(node: Option<&str>) -> std::io::Result<()> {
        let mut s = Self::load();
        if s.output.as_deref() == node {
            return Ok(());
        }
        s.output = node.map(str::to_string);
        s.save()
    }

    /// Remembers the kind of tip picked and saves.
    pub fn store_cue_type(kind: &str) -> std::io::Result<()> {
        let mut s = Self::load();
        s.cue_type = Some(kind.to_string());
        s.save()
    }

    /// Remembers the mic volume for `node` and saves.
    pub fn store_mic_volume(node: &str, fraction: f32) -> std::io::Result<()> {
        let mut s = Self::load();
        s.mic_volume.insert(node.to_string(), fraction);
        s.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_node_names_with_dots() {
        let mut s = Settings::default();
        s.mic_volume.insert("alsa_input.pci-0000_00_1f.3.analog-stereo".into(), 0.37);
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.mic_volume, s.mic_volume);
        assert!(toml::from_str::<Settings>("").unwrap().mic_volume.is_empty());
    }
}
