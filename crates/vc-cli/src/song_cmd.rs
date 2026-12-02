//! `vcoach song check|show <file.abc>`: read a song file and say what is wrong, or print it
//! phrase by phrase so a transcription can be checked before it is sung.

use std::process::ExitCode;
use vc_songs::Song;

fn read(file: &str) -> Result<Song, ExitCode> {
    let text = std::fs::read_to_string(file).map_err(|e| {
        eprintln!("vcoach: cannot read {file}: {e}");
        ExitCode::FAILURE
    })?;
    let id =
        std::path::Path::new(file).file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned());
    vc_songs::abc::parse(&id, &text).map_err(|errors| {
        eprintln!("vcoach: {file} has problems:");
        for e in errors {
            eprintln!("  {e}");
        }
        ExitCode::from(2)
    })
}

/// Note name with octave, sharps for black keys: 61 → "C#4".
fn note_name(m: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[m.rem_euclid(12) as usize], m.div_euclid(12) - 1)
}

/// `vcoach song list`: the shipped songs and the singer's own (`songs/` in the data folder).
pub fn list() -> ExitCode {
    let user = vc_log::paths::data_dir().map(|d| d.join("songs"));
    let (songs, bad) = vc_songs::builtin::all(user.as_deref());
    for s in &songs {
        let phrases = s.phrases().count();
        let range =
            s.range().map_or(String::new(), |(lo, hi)| format!(", {}–{}", note_name(lo), note_name(hi)));
        let lang = s.language.as_deref().unwrap_or("?");
        out!("{:<36} {} ({lang}, {phrases} phrases{range})", s.id, s.title);
    }
    for (file, why) in bad {
        eprintln!("vcoach: songs/{file}: {why}");
    }
    if let Some(dir) = user {
        out!("");
        out!("Your own songs go in {}/<pack>/<id>.abc (see docs/song-format.md).", dir.display());
    }
    ExitCode::SUCCESS
}

/// `vcoach song check <file>`.
pub fn check(file: &str) -> ExitCode {
    match read(file) {
        Ok(s) => {
            let phrases = s.phrases().count();
            let range = s
                .range()
                .map_or("no notes".into(), |(lo, hi)| format!("{} to {}", note_name(lo), note_name(hi)));
            out!("{}: {} parts, {phrases} phrases, range {range}.", s.title, s.parts.len());
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

/// `vcoach song show <file> [--json]`.
pub fn show(file: &str, json: bool) -> ExitCode {
    let s = match read(file) {
        Ok(s) => s,
        Err(code) => return code,
    };
    if json {
        match serde_json::to_string_pretty(&s) {
            Ok(t) => out!("{t}"),
            Err(e) => {
                eprintln!("vcoach: {e}");
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    out!("{}", s.title);
    for line in [&s.composer, &s.origin, &s.book, &s.source, &s.transcription].into_iter().flatten() {
        out!("  {line}");
    }
    let range =
        s.range().map_or(String::new(), |(lo, hi)| format!(", range {} to {}", note_name(lo), note_name(hi)));
    out!("  key {}, {:.0} quarter notes a minute{range}", s.key, s.tempo_qpm);
    let mut n = 0;
    for part in &s.parts {
        out!("");
        if !part.name.is_empty() {
            out!("{}", part.name);
        }
        for ph in &part.phrases {
            n += 1;
            let secs = ph.length_q() * s.quarter_s();
            out!("  Phrase {n} ({secs:.1} s): {}", ph.text(0));
            let cells: Vec<String> = ph
                .notes
                .iter()
                .filter(|x| x.midi.is_some())
                .map(|x| {
                    let syl = x.syllables.first().cloned().flatten().map_or("·".into(), |s| s.text);
                    format!("{}={syl}", note_name(x.midi.unwrap_or(0)))
                })
                .collect();
            out!("    {}", cells.join(" "));
            for v in 1..ph.verses {
                out!("    verse {}: {}", v + 1, ph.text(v));
            }
        }
    }
    if !s.words.is_empty() {
        out!("");
        for w in &s.words {
            out!("  {w}");
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_names() {
        assert_eq!((note_name(60), note_name(61), note_name(45)), ("C4".into(), "C#4".into(), "A2".into()));
    }
}
