//! Lines up two logged takes (their frame CSVs) and prints the alignment, for reading by eye:
//! `cargo run -p vc-log --example align <reference.audio.csv> <take.audio.csv>`. Reads only.

use vc_dsp::expression::ExprFrame;
use vc_log::voice::read_frames_csv;

fn frames(path: &str) -> Vec<ExprFrame> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    read_frames_csv(&text)
        .iter()
        .filter(|f| f.stage == "sing")
        .map(|f| ExprFrame {
            t: f.t_ms / 1000.0,
            midi: f.f0_hz.filter(|hz| *hz > 0.0).map(|hz| (69.0 + 12.0 * (hz / 440.0).log2()) as f32),
            db: f.loudness_dbfs as f32,
        })
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [r, t] = args.as_slice() else {
        eprintln!("usage: align <reference.audio.csv> <take.audio.csv>");
        std::process::exit(2);
    };
    let Some(a) = vc_dsp::align::align(&frames(r), &frames(t), 0.01) else {
        println!("nothing to align (no voice in one of them)");
        return;
    };
    println!(
        "similarity {:.0}, key offset {:+.0} cents, level {:+.1} dB, tempo {:.2}",
        a.similarity, a.key_offset_cents, a.level_offset_db, a.tempo
    );
    for s in &a.sections {
        println!(
            "  ref {:5.2}–{:5.2}s  take {:5.2}–{:5.2}s  note {:>6}  pitch {:>6}  loud {:>6}  tempo {:.2}",
            s.ref_start_s,
            s.ref_end_s,
            s.take_start_s,
            s.take_end_s,
            s.ref_midi.map_or("glide".into(), |m| format!("{m:.1}")),
            s.pitch_cents.map_or("-".into(), |c| format!("{c:+.0}c")),
            s.loudness_db.map_or("-".into(), |d| format!("{d:+.1}")),
            s.tempo
        );
    }
}
