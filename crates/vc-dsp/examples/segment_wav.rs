//! Prints the notes and glides found in WAV recordings (live tracker + segmentation), for checking
//! the segmenter on real voices.
//!
//!   cargo run --release -p vc-dsp --example segment_wav -- ~/.local/share/vocal-coach/spike-recordings/*.wav

use vc_core::Note;
use vc_dsp::notes::{points_from_frames, segment};
use vc_dsp::pitch::PitchTracker;
use vc_dsp::pitch::mpm::{Mpm, MpmConfig};

fn read_wav(path: &str) -> (Vec<f32>, u32) {
    let mut r = hound::WavReader::open(path).expect("open wav");
    let spec = r.spec();
    let ch = spec.channels as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let scale = (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.unwrap() as f32 / scale).collect()
        }
    };
    (raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect(), spec.sample_rate)
}

fn main() {
    for path in std::env::args().skip(1) {
        let (samples, sr) = read_wav(&path);
        let mut mpm = Mpm::new(MpmConfig { sample_rate: sr, hop: sr as usize / 100, ..MpmConfig::default() });
        let mut frames = Vec::new();
        mpm.push(&samples, &mut frames);
        let s = segment(&points_from_frames(&frames, sr), 0.01);
        println!("{path}: {} notes, {} glides", s.notes.len(), s.glides.len());
        for n in &s.notes {
            let (note, cents) =
                Note::nearest(440.0 * 2f64.powf((f64::from(n.midi) - 69.0) / 12.0)).expect("in range");
            let onset = n.onset_cents.map_or(String::new(), |c| format!("  onset {c:+.0}"));
            println!(
                "  note  {:6.2}–{:6.2} s  {note:<4}{cents:+4.0} cents  steadiness {:3.0}  drift {:+4.0}{onset}",
                n.start_s, n.end_s, n.steadiness_cents, n.drift_cents
            );
        }
        for g in &s.glides {
            println!(
                "  glide {:6.2}–{:6.2} s  {:?}  {:+.1} semitones at {:.1}/s",
                g.start_s,
                g.end_s,
                g.kind,
                g.to_midi - g.from_midi,
                g.semitones_per_s()
            );
        }
    }
}
