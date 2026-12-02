//! Prints the expression analysis of every sung take in the data folder (or of the session folders
//! given), for reading by eye on real recordings: `cargo run -p vc-log --example expression
//! [session folder…]`. Reads only; writes nothing.

use vc_log::voice::read_frames_csv;

fn main() {
    let root = vc_log::paths::data_dir().expect("a data folder");
    let sessions = root.join("sessions");
    let mut folders: Vec<std::path::PathBuf> = match std::env::args().skip(1).collect::<Vec<_>>() {
        a if a.is_empty() => std::fs::read_dir(&sessions).unwrap().flatten().map(|e| e.path()).collect(),
        a => a.iter().map(|f| sessions.join(f)).collect(),
    };
    folders.sort();
    for dir in folders {
        let Ok(text) = std::fs::read(dir.join("session.json")) else { continue };
        let Ok(s) = serde_json::from_slice::<vc_log::Session>(&text) else { continue };
        for t in &s.takes {
            let Some(csv) = &t.frames_csv else { continue };
            let Ok(text) = std::fs::read_to_string(dir.join(csv)) else { continue };
            let Some(e) = vc_log::expression::from_frames(&read_frames_csv(&text)) else { continue };
            let l = e.loudness.map_or("-".into(), |l| {
                format!(
                    "range {:.1} dB, peak at {:.2}, rise {:.1}/fall {:.1} dB/s, {} swells",
                    l.range_db, l.peak_at, l.rise_db_per_s, l.fall_db_per_s, l.swells
                )
            });
            let vib: Vec<String> = e
                .notes
                .iter()
                .filter(|n| n.long)
                .map(|n| {
                    n.vibrato.map_or("straight".into(), |v| {
                        format!("{:.2}s@{:.1}Hz±{:.0}c", v.onset_s, v.rate_hz, v.extent_cents)
                    })
                })
                .collect();
            println!(
                "{} {:>16} {:>5.1}s notes {:>2} slides {} ({} st/s) scoops {} gaps {} | {l} | vibrato [{}]",
                dir.file_name().unwrap().to_string_lossy(),
                t.drill_id,
                e.span_s,
                e.notes.len(),
                e.slides.count,
                e.slides.median_speed.map_or("-".into(), |x| format!("{x:.0}")),
                e.slides.scoops,
                e.timing.gaps,
                vib.join(" ")
            );
        }
    }
}
