//! What one take asks for, and the reference the singer hears before their turn.

/// The pitch course of one reference sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// One steady note (MIDI).
    Steady(f32),
    /// A smooth glide from `low` up to `top` and back down (MIDI), over the whole tone.
    Siren { low: f32, top: f32 },
    /// The singer's own model take number `index` of the drill's model list (P1-24).
    Model(u32),
}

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
            | Task::Messa { target } => *target,
            Task::Scale { notes } => notes.first().copied().unwrap_or(0.0),
            Task::Siren { top, .. } => *top,
            Task::Hiss { .. } => 0.0,
        }
    }

    /// The take has a note to sing (everything but a hiss).
    pub fn has_target(&self) -> bool {
        !matches!(self, Task::Hiss { .. })
    }

    /// Every note the singer should land on, in order (the siren: its low and top).
    pub fn notes(&self) -> Vec<f32> {
        match self {
            Task::Single { target }
            | Task::Model { target, .. }
            | Task::Sustain { target }
            | Task::Vowels { target, .. }
            | Task::Messa { target } => vec![*target],
            Task::Hiss { .. } => Vec::new(),
            Task::Scale { notes } => notes.clone(),
            Task::Siren { low, top } => vec![*low, *top],
        }
    }

    /// The reference, filling `listen_s` seconds.
    pub fn reference(&self, listen_s: f32) -> Vec<Tone> {
        match self {
            Task::Single { target }
            | Task::Sustain { target }
            | Task::Vowels { target, .. }
            | Task::Messa { target } => {
                vec![Tone { start_s: 0.0, dur_s: listen_s, shape: Shape::Steady(*target) }]
            }
            Task::Hiss { .. } => Vec::new(),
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
        }
    }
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
}
