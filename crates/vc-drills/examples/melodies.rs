//! Prints a few generated melodies as note names (P5-01), to read them by eye.
//! `cargo run -p vc-drills --example melodies [low] [high]`
use vc_core::Note;
use vc_drills::theory::{MelodyRules, melody};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let low: Note = args.get(1).map_or("A2", String::as_str).parse().expect("a note name");
    let high: Note = args.get(2).map_or("A3", String::as_str).parse().expect("a note name");
    let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        s.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33
    };
    for length in 3..=8 {
        for _ in 0..3 {
            let rules = MelodyRules { length, ..Default::default() };
            match melody(low.midi(), high.midi(), rules, &mut next) {
                Some(m) => {
                    let names: Vec<String> =
                        m.notes.iter().filter_map(|&n| Note::from_midi(n)).map(|n| n.to_string()).collect();
                    let key = Note::from_midi(m.tonic).map_or("?".into(), |n| n.pitch_class().to_string());
                    println!("{length}: {key} major: {}", names.join(" "));
                }
                None => println!("{length}: does not fit"),
            }
        }
    }
}
