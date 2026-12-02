//! What one take asks for, and the reference the singer hears before their turn.

use crate::def::Timing;

/// The pitch course of one reference sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// One steady note (MIDI).
    Steady(f32),
    /// A smooth glide from `low` up to `top` and back down (MIDI), over the whole tone.
    Siren { low: f32, top: f32 },
    /// The singer's own model take number `index` of the drill's model list (P1-24).
    Model(u32),
    /// A steady drone on this note (MIDI) under the whole take.
    Drone(f32),
    /// The recording the singer imitates (the app holds its audio).
    Recording,
    /// Up to four notes struck together (MIDI); `n` of `notes` are used.
    Chord { notes: [f32; 4], n: u8 },
}

impl Shape {
    /// A chord of the first four of `midi`.
    pub fn chord(midi: &[i32]) -> Shape {
        let mut notes = [0.0; 4];
        for (slot, &m) in notes.iter_mut().zip(midi) {
            *slot = m as f32;
        }
        Shape::Chord { notes, n: midi.len().min(4) as u8 }
    }
}

/// Seconds of drone alone before a drone take's pattern plays over it.
pub const DRONE_LEAD_S: f32 = 1.0;

/// One sound of the reference, placed relative to the start of the take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub start_s: f32,
    pub dur_s: f32,
    pub shape: Shape,
}

/// What the singer is asked to sing back.
#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    /// Pitch matching: one note.
    Single { target: f32 },
    /// A note pattern (for example 1-2-3-4-5-4-3-2-1), each note `listen_s / notes.len()` long.
    Scale { notes: Vec<f32> },
    /// A siren from `low` up to the target band at `top` and back.
    Siren { low: f32, top: f32 },
    /// Pitch matching against the singer's own model take `index` (P1-24); `target` is the pitch
    /// sung in it.
    Model { index: u32, target: f32 },
    /// Hold one note (sustain and longest-note drills).
    Sustain { target: f32 },
    /// A hiss ("s") or buzz ("z"), no reference and no target note.
    Hiss { sound: String },
    /// One note on each vowel in turn, `each_s` seconds each.
    Vowels { target: f32, vowels: Vec<String>, each_s: f32 },
    /// One note, soft → loud → soft.
    Messa { target: f32 },
    /// A melody or interval (P5-03): `notes` (MIDI), each `note_s` long. The reference plays the
    /// first `heard` of them: all of them for an echo, only the first when the singer sings an
    /// interval from its name ([`Task::label`] says what is asked).
    Melody { notes: Vec<f32>, note_s: f32, heard: u32 },
    /// Scale degrees over a drone on `tonic` (P5-07): the drone plays under the whole take, the
    /// pattern `notes` is played once over it, then the singer sings it against the drone.
    Drone { tonic: f32, notes: Vec<f32>, note_s: f32 },
    /// A free phrase (P4-01): no reference and no target notes; the turn lasts up to `max_s`
    /// seconds. `text` is what the plan asked to sing, if it said.
    Phrase { max_s: f32, text: Option<String> },
    /// Imitation (P4-05): the reference plays, then the singer copies it.
    Imitate { reference: std::sync::Arc<crate::imitate::ImitateRef> },
    /// One take of a contrast set (P4-06): hold `target` in `way` (one of `pair`'s three).
    Contrast { target: f32, pair: crate::def::ContrastPair, way: &'static str },
    /// Phrases of a song, with their words, in the singer's range.
    Song { section: std::sync::Arc<crate::song::SongSection> },
}

impl Task {
    /// The note a take is named after: the target, the scale's first note, or the siren's top
    /// (0 for a hiss, which has no note).
    pub fn main_target(&self) -> f32 {
        match self {
            Task::Single { target }
            | Task::Model { target, .. }
            | Task::Sustain { target }
            | Task::Vowels { target, .. }
            | Task::Messa { target }
            | Task::Contrast { target, .. } => *target,
            Task::Scale { notes } | Task::Melody { notes, .. } | Task::Drone { notes, .. } => {
                notes.first().copied().unwrap_or(0.0)
            }
            Task::Siren { top, .. } => *top,
            Task::Song { section } => section.notes.first().map_or(0.0, |n| n.midi),
            Task::Hiss { .. } | Task::Phrase { .. } => 0.0,
            Task::Imitate { reference } => median_pitch(&reference.frames).unwrap_or(0.0),
        }
    }

    /// The take has a note to sing (everything but a hiss and a free phrase).
    pub fn has_target(&self) -> bool {
        !matches!(self, Task::Hiss { .. } | Task::Phrase { .. })
    }

    /// Every note the singer should land on, in order (the siren: its low and top).
    pub fn notes(&self) -> Vec<f32> {
        match self {
            Task::Single { target }
            | Task::Model { target, .. }
            | Task::Sustain { target }
            | Task::Vowels { target, .. }
            | Task::Messa { target }
            | Task::Contrast { target, .. } => vec![*target],
            Task::Hiss { .. } | Task::Phrase { .. } | Task::Imitate { .. } => Vec::new(),
            Task::Scale { notes } | Task::Melody { notes, .. } | Task::Drone { notes, .. } => notes.clone(),
            Task::Siren { low, top } => vec![*low, *top],
            Task::Song { section } => section.scored_notes(),
        }
    }

    /// The reference, filling `listen_s` seconds.
    pub fn reference(&self, listen_s: f32) -> Vec<Tone> {
        match self {
            Task::Single { target }
            | Task::Sustain { target }
            | Task::Vowels { target, .. }
            | Task::Messa { target }
            | Task::Contrast { target, .. } => {
                vec![Tone { start_s: 0.0, dur_s: listen_s, shape: Shape::Steady(*target) }]
            }
            Task::Hiss { .. } | Task::Phrase { .. } => Vec::new(),
            Task::Imitate { reference } => {
                vec![Tone { start_s: 0.0, dur_s: reference.dur_s, shape: Shape::Recording }]
            }
            Task::Scale { notes } => {
                let each = listen_s / notes.len().max(1) as f32;
                notes
                    .iter()
                    .enumerate()
                    .map(|(i, &m)| Tone { start_s: i as f32 * each, dur_s: each, shape: Shape::Steady(m) })
                    .collect()
            }
            Task::Siren { low, top } => {
                vec![Tone { start_s: 0.0, dur_s: listen_s, shape: Shape::Siren { low: *low, top: *top } }]
            }
            Task::Model { index, .. } => {
                vec![Tone { start_s: 0.0, dur_s: listen_s, shape: Shape::Model(*index) }]
            }
            Task::Melody { notes, note_s, heard, .. } => notes
                .iter()
                .take(*heard as usize)
                .enumerate()
                .map(|(i, &m)| Tone { start_s: i as f32 * note_s, dur_s: *note_s, shape: Shape::Steady(m) })
                .collect(),
            Task::Song { section } => section
                .notes
                .iter()
                .map(|n| Tone { start_s: n.start_s, dur_s: n.dur_s, shape: Shape::Steady(n.midi) })
                .collect(),
            // The drone needs the whole take's timing: see [`Task::tones`].
            Task::Drone { notes, note_s, .. } => notes
                .iter()
                .enumerate()
                .map(|(i, &m)| Tone {
                    start_s: DRONE_LEAD_S + i as f32 * note_s,
                    dur_s: *note_s,
                    shape: Shape::Steady(m),
                })
                .collect(),
        }
    }

    /// Everything to play for a take with `timing` (from [`Task::timing`]): the reference, plus for
    /// a drone take the drone under the whole take, listen, gap and turn.
    pub fn tones(&self, timing: Timing) -> Vec<Tone> {
        let mut tones = Vec::new();
        if let Task::Drone { tonic, .. } = self {
            let dur_s = timing.listen_s + timing.gap_s + timing.sing_s;
            tones.push(Tone { start_s: 0.0, dur_s, shape: Shape::Drone(*tonic) });
        }
        tones.extend(self.reference(timing.listen_s));
        tones
    }

    /// What a melody take asks for, in words: "perfect fifth up" for two notes, "melody of 5 notes"
    /// for more. Empty for other tasks.
    pub fn label(&self) -> String {
        match self {
            Task::Melody { notes, .. } if notes.len() == 2 => {
                let semis = (notes[1] - notes[0]).round() as i32;
                match crate::theory::Interval::from_semitones(semis.abs()) {
                    Some(i) => format!("{} {}", i.long(), if semis > 0 { "up" } else { "down" }),
                    None if semis == 0 => "the same note twice".into(),
                    None => format!("{} semitones {}", semis.abs(), if semis > 0 { "up" } else { "down" }),
                }
            }
            Task::Melody { notes, .. } => format!("melody of {} notes", notes.len()),
            Task::Song { section } => format!("{}: {}", section.title, section.label.to_lowercase()),
            Task::Drone { tonic, notes, .. } => {
                let degrees: Vec<String> = notes
                    .iter()
                    .map(|n| {
                        let semis = (n - tonic).round() as i32;
                        let step = crate::theory::Mode::Major
                            .steps()
                            .iter()
                            .position(|&s| s == semis.rem_euclid(12));
                        step.map_or("?".into(), |k| (k as i32 + 1 + 7 * semis.div_euclid(12)).to_string())
                    })
                    .collect();
                format!("{} over the drone", degrees.join("-"))
            }
            _ => String::new(),
        }
    }

    /// The take's timing: the drill's, except that a melody's reference lasts as long as its heard
    /// notes and the turn is long enough for all of its notes (1.6 × their length plus 2 s).
    pub fn timing(&self, drill: Timing) -> Timing {
        match self {
            Task::Melody { notes, note_s, heard, .. } => Timing {
                listen_s: *heard as f32 * note_s,
                gap_s: drill.gap_s,
                sing_s: drill.sing_s.max(notes.len() as f32 * note_s * 1.6 + 2.0),
            },
            Task::Drone { notes, note_s, .. } => Timing {
                listen_s: DRONE_LEAD_S + notes.len() as f32 * note_s,
                gap_s: drill.gap_s,
                sing_s: drill.sing_s.max(notes.len() as f32 * note_s * 1.6 + 2.0),
            },
            Task::Phrase { max_s, .. } => Timing { sing_s: *max_s, ..drill },
            Task::Song { section } => Timing {
                listen_s: section.dur_s(),
                gap_s: drill.gap_s,
                sing_s: drill.sing_s.max(section.dur_s() * 1.4 + 2.0),
            },
            Task::Imitate { reference } => Timing {
                listen_s: reference.dur_s,
                gap_s: drill.gap_s,
                sing_s: drill.sing_s.max(reference.dur_s * 1.6 + 2.0),
            },
            _ => drill,
        }
    }
}

/// Median voiced pitch of a track.
fn median_pitch(f: &[vc_dsp::expression::ExprFrame]) -> Option<f32> {
    let mut v: Vec<f32> = f.iter().filter_map(|x| x.midi).collect();
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_reference_plays_its_notes_back_to_back() {
        let t = Task::Scale { notes: vec![48.0, 50.0, 52.0] };
        let r = t.reference(1.5);
        assert_eq!(r.len(), 3);
        assert_eq!(r[1], Tone { start_s: 0.5, dur_s: 0.5, shape: Shape::Steady(50.0) });
        assert_eq!(t.main_target(), 48.0);
        let s = Task::Siren { low: 45.0, top: 57.0 };
        assert_eq!(s.reference(4.0)[0].shape, Shape::Siren { low: 45.0, top: 57.0 });
        assert_eq!(s.main_target(), 57.0);
    }

    #[test]
    fn a_melody_plays_its_heard_notes_and_sets_its_own_timing() {
        let echo = Task::Melody { notes: vec![48.0, 55.0], note_s: 0.7, heard: 2 };
        let r = echo.reference(99.0);
        assert_eq!(r.len(), 2);
        assert_eq!(r[1], Tone { start_s: 0.7, dur_s: 0.7, shape: Shape::Steady(55.0) });
        let drill = Timing { listen_s: 1.2, gap_s: 0.5, sing_s: 4.0 };
        let t = echo.timing(drill);
        assert!((t.listen_s - 1.4).abs() < 1e-6 && t.gap_s == 0.5 && t.sing_s == 4.24);
        let named = Task::Melody { notes: vec![48.0, 55.0], note_s: 0.7, heard: 1 };
        assert_eq!(named.reference(99.0).len(), 1);
        assert!((named.timing(drill).listen_s - 0.7).abs() < 1e-6);
        assert_eq!(Task::Single { target: 50.0 }.timing(drill), drill);
        assert_eq!(echo.label(), "perfect fifth up");
        let down = Task::Melody { notes: vec![55.0, 52.0], note_s: 0.7, heard: 1 };
        assert_eq!(down.label(), "minor third down");
        let tune = Task::Melody { notes: vec![48.0, 50.0, 52.0], note_s: 0.5, heard: 3 };
        assert_eq!(tune.label(), "melody of 3 notes");
    }
}
