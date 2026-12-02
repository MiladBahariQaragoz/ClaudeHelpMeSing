//! A reader for the subset of ABC notation 2.1 that sung tunes need.
//!
//! Supported: the header fields `X T C O B S Z N M L Q K R G H D F W`, `%%vc-language` and
//! `%%vc-license`; in the body `P:` parts, `w:` lyrics (one line per verse, `+:` to continue a
//! line), `W:` words, `K: L: M: Q:` changes (also inline as `[K:…]`), notes with accidentals,
//! octave marks and lengths, rests (`z`, `x`), ties, broken rhythm (`>` `<`), tuplets (`(3` and
//! `(p:q:r`), chords (the first note is the melody), bar lines, slurs, grace notes, decorations,
//! chord symbols and annotations (all skipped), and `\` at the end of a line to continue a phrase.
//!
//! Not supported, with an error that says so: repeat signs and numbered endings (write the
//! repeat out, so every line is sung once, in order), multi-bar rests (`Z`), and microtonal
//! accidentals.
//!
//! Conventions this reader adds (they stay valid ABC for other tools):
//! - every line of music is one phrase, the unit a singer learns at a time;
//! - notes joined by a tie are one sung note and take one syllable;
//! - rests take no syllable (as in ABC).

use crate::{Note, Part, Phrase, Song, Syllable};

/// A problem in an ABC file, with its 1-based line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// A note before ties are merged and lyrics aligned.
#[derive(Clone, Debug)]
struct RawNote {
    midi: Option<i32>,
    length_q: f64,
    bar: u32,
    tie: bool,
}

#[derive(Debug, Default)]
struct RawPhrase {
    part: usize,
    notes: Vec<RawNote>,
    /// One lyric line per verse, with the line it came from.
    verses: Vec<(usize, String)>,
    /// The phrase goes on in the next music line (`\` at the end).
    open: bool,
}

/// Key signature: the alteration (semitones) of each letter C..B.
#[derive(Clone, Copy, Debug, PartialEq)]
struct KeySig([i32; 7]);

/// Letters in the order sharps are added (F C G D A E B), as indices into C D E F G A B.
const SHARP_ORDER: [usize; 7] = [3, 0, 4, 1, 5, 2, 6];
const LETTER_SEMIS: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

fn letter_index(c: char) -> Option<usize> {
    "CDEFGAB".find(c.to_ascii_uppercase())
}

/// Parses a `K:` value: tonic, mode, then explicit accidentals (`K:D phr ^f`).
fn parse_key(v: &str) -> Result<KeySig, String> {
    let v = v.split('%').next().unwrap_or("").trim();
    if v.is_empty() || v.eq_ignore_ascii_case("none") {
        return Ok(KeySig([0; 7]));
    }
    let mut chars = v.chars().peekable();
    let tonic = chars.next().and_then(letter_index).ok_or_else(|| format!("K:{v}: no key note"))?;
    let mut alter = 0;
    match chars.peek() {
        Some('#') => {
            alter = 1;
            chars.next();
        }
        Some('b') => {
            alter = -1;
            chars.next();
        }
        _ => {}
    }
    let rest: String = chars.collect();
    let mut words = rest.split_whitespace().peekable();
    // The mode may follow the tonic directly ("Ador", "Bbm") or after a space ("D phr").
    let mut mode = "";
    if let Some(w) = words.peek()
        && !w.starts_with(['^', '_', '='])
    {
        mode = words.next().unwrap_or("");
    }
    let mode_shift = match mode.to_ascii_lowercase().get(..3.min(mode.len())).unwrap_or("") {
        "" | "maj" | "ion" => 0,
        "m" | "mi" | "min" | "aeo" => -3,
        "mix" => -1,
        "dor" => -2,
        "phr" => -4,
        "lyd" => 1,
        "loc" => -5,
        other if other.starts_with('m') && mode.len() == 1 => -3,
        _ => return Err(format!("K:{v}: unknown mode {mode:?}")),
    };
    // Fifths of the major key on this tonic: C 0, G 1, D 2, … F -1, Bb -2, …
    const MAJOR_FIFTHS: [i32; 7] = [0, 2, 4, -1, 1, 3, 5];
    let fifths = MAJOR_FIFTHS[tonic] + 7 * alter + mode_shift;
    if !(-7..=7).contains(&fifths) {
        return Err(format!("K:{v}: more than seven sharps or flats"));
    }
    let mut sig = [0; 7];
    if fifths > 0 {
        for &l in &SHARP_ORDER[..fifths as usize] {
            sig[l] = 1;
        }
    } else {
        for &l in SHARP_ORDER.iter().rev().take((-fifths) as usize) {
            sig[l] = -1;
        }
    }
    for w in words {
        let (acc, letter) = w.split_at(w.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(w.len()));
        let l = letter
            .chars()
            .next()
            .and_then(letter_index)
            .ok_or_else(|| format!("K:{v}: bad accidental {w}"))?;
        sig[l] = match acc {
            "^" => 1,
            "^^" => 2,
            "_" => -1,
            "__" => -2,
            "=" => 0,
            _ => return Err(format!("K:{v}: bad accidental {w}")),
        };
    }
    Ok(KeySig(sig))
}

fn parse_fraction(s: &str) -> Option<f64> {
    let (a, b) = s.trim().split_once('/')?;
    let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (b > 0.0).then_some(a / b)
}

/// `M:` as (beats, unit), `None` for free meter.
fn parse_meter(v: &str) -> Result<Option<(u32, u32)>, String> {
    let v = v.split('%').next().unwrap_or("").trim();
    match v {
        "C" => Ok(Some((4, 4))),
        "C|" => Ok(Some((2, 2))),
        "none" | "" => Ok(None),
        _ => {
            let (a, b) = v.split_once('/').ok_or_else(|| format!("M:{v}: not a meter"))?;
            let a: u32 = a.trim().parse().map_err(|_| format!("M:{v}: not a meter"))?;
            let b: u32 = b.trim().parse().map_err(|_| format!("M:{v}: not a meter"))?;
            Ok(Some((a, b)))
        }
    }
}

/// `Q:` as quarter notes per minute; `unit` (a fraction of a whole note) is used when the field
/// gives only a number.
fn parse_tempo(v: &str, unit: f64) -> Result<f64, String> {
    let v = v.split('%').next().unwrap_or("");
    // Drop quoted text ("Allegro").
    let mut plain = String::new();
    let mut quoted = false;
    for c in v.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted {
            plain.push(c);
        }
    }
    let plain = plain.trim();
    let (beat, bpm) = match plain.split_once('=') {
        Some((b, n)) => {
            // "1/4 1/8=60" (several beats) adds them up.
            let beat: f64 = b.split_whitespace().filter_map(parse_fraction).sum();
            (beat, n.trim().parse::<f64>().map_err(|_| format!("Q:{v}: not a tempo"))?)
        }
        None => (unit, plain.parse::<f64>().map_err(|_| format!("Q:{v}: not a tempo"))?),
    };
    if beat <= 0.0 || bpm <= 0.0 {
        return Err(format!("Q:{v}: not a tempo"));
    }
    Ok(bpm * beat * 4.0)
}

/// The default unit note length for a meter (ABC 2.1, 3.1.7).
fn default_unit(meter: Option<(u32, u32)>) -> f64 {
    match meter {
        Some((a, b)) if (a as f64 / b as f64) < 0.75 => 1.0 / 16.0,
        _ => 1.0 / 8.0,
    }
}

/// Reads a length suffix ("3", "/", "//", "3/2", "/4") at `i`; returns the multiplier.
fn read_length(s: &[char], i: &mut usize) -> f64 {
    let mut num = String::new();
    while *i < s.len() && s[*i].is_ascii_digit() {
        num.push(s[*i]);
        *i += 1;
    }
    let mut m: f64 = if num.is_empty() { 1.0 } else { num.parse().unwrap_or(1.0) };
    while *i < s.len() && s[*i] == '/' {
        *i += 1;
        let mut den = String::new();
        while *i < s.len() && s[*i].is_ascii_digit() {
            den.push(s[*i]);
            *i += 1;
        }
        m /= if den.is_empty() { 2.0 } else { den.parse().unwrap_or(2.0) };
    }
    m
}

/// The parser's running state over the body.
struct Body {
    key: KeySig,
    unit: f64,
    meter: Option<(u32, u32)>,
    /// Accidentals written in the current bar: (letter, octave) → alteration.
    bar_acc: Vec<((usize, i32), i32)>,
    bar: u32,
    /// Tuplet: notes left, and the factor they get.
    tuplet: Option<(u32, f64)>,
    /// Broken rhythm: the factor the next note gets.
    next_factor: Option<f64>,
}

impl Body {
    fn compound(&self) -> bool {
        matches!(self.meter, Some((a, 8)) if a % 3 == 0 && a > 3)
    }

    fn new_bar(&mut self) {
        self.bar_acc.clear();
        self.bar += 1;
    }

    /// Applies tuplet and broken-rhythm factors to a new note's length.
    fn scale(&mut self, mut len: f64) -> f64 {
        if let Some((left, f)) = self.tuplet {
            len *= f;
            self.tuplet = (left > 1).then_some((left - 1, f));
        }
        if let Some(f) = self.next_factor.take() {
            len *= f;
        }
        len
    }
}

/// Reads one pitch (accidental, letter, octave marks) at `i`; `None` if there is no note there.
fn read_pitch(s: &[char], i: &mut usize, body: &mut Body) -> Result<Option<i32>, String> {
    let start = *i;
    let mut acc: Option<i32> = None;
    loop {
        match s.get(*i) {
            Some('^') => {
                acc = Some(acc.unwrap_or(0) + 1);
                *i += 1;
            }
            Some('_') => {
                acc = Some(acc.unwrap_or(0) - 1);
                *i += 1;
            }
            Some('=') => {
                acc = Some(0);
                *i += 1;
            }
            _ => break,
        }
    }
    if acc.is_some() && s.get(*i) == Some(&'/') {
        return Err("microtonal accidentals are not supported".into());
    }
    let Some(&c) = s.get(*i) else {
        *i = start;
        return Ok(None);
    };
    let Some(l) = letter_index(c).filter(|_| "CDEFGABcdefgab".contains(c)) else {
        if acc.is_some() {
            return Err(format!("an accidental without a note before {c:?}"));
        }
        *i = start;
        return Ok(None);
    };
    *i += 1;
    let mut octave = if c.is_ascii_uppercase() { 4 } else { 5 };
    while let Some(&m) = s.get(*i) {
        match m {
            '\'' => octave += 1,
            ',' => octave -= 1,
            _ => break,
        }
        *i += 1;
    }
    let alter = match acc {
        Some(a) => {
            body.bar_acc.retain(|(k, _)| *k != (l, octave));
            body.bar_acc.push(((l, octave), a));
            a
        }
        None => body.bar_acc.iter().find(|(k, _)| *k == (l, octave)).map_or(body.key.0[l], |(_, a)| *a),
    };
    Ok(Some(12 * (octave + 1) + LETTER_SEMIS[l] + alter))
}

/// Applies an inline or body field that changes how notes read.
fn body_field(body: &mut Body, name: char, value: &str, tempo: &mut Option<f64>) -> Result<(), String> {
    match name {
        'K' => body.key = parse_key(value)?,
        'L' => body.unit = parse_fraction(value).ok_or_else(|| format!("L:{value}: not a length"))?,
        'M' => body.meter = parse_meter(value)?,
        // Only the first tempo counts: a phrase is practised at one speed.
        'Q' if tempo.is_none() => *tempo = Some(parse_tempo(value, body.unit)?),
        _ => {}
    }
    Ok(())
}

/// Reads one line of music into `notes`.
fn music_line(
    line: &str,
    body: &mut Body,
    notes: &mut Vec<RawNote>,
    tempo: &mut Option<f64>,
) -> Result<(), String> {
    let s: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        match c {
            ' ' | '\t' | '`' | 'y' | ')' | '.' | '~' | 'H' | 'L' | 'M' | 'O' | 'P' | 'S' | 'T' | 'u'
            | 'v' => i += 1,
            '%' => break,
            '\\' => break,
            '"' => {
                i += 1;
                while i < s.len() && s[i] != '"' {
                    i += 1;
                }
                i += 1;
            }
            '!' | '+' => {
                let end =
                    s[i + 1..].iter().position(|&x| x == c).ok_or_else(|| format!("unclosed {c}…{c}"))?;
                i += end + 2;
            }
            '{' => {
                let end = s[i..].iter().position(|&x| x == '}').ok_or("unclosed grace notes {…}")?;
                i += end + 1;
            }
            ':' => return Err("repeat signs are not supported: write the repeat out".into()),
            '|' => {
                i += 1;
                while i < s.len() && matches!(s[i], '|' | ']') {
                    i += 1;
                }
                if s.get(i).is_some_and(|c| c.is_ascii_digit() || *c == ':') {
                    return Err("repeats and numbered endings are not supported: write them out".into());
                }
                body.new_bar();
            }
            '(' => {
                i += 1;
                if s.get(i).is_some_and(|c| c.is_ascii_digit()) {
                    let mut nums = Vec::new();
                    loop {
                        let mut n = String::new();
                        while i < s.len() && s[i].is_ascii_digit() {
                            n.push(s[i]);
                            i += 1;
                        }
                        nums.push(n.parse::<u32>().ok());
                        if s.get(i) == Some(&':') {
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    let p = nums[0].ok_or("bad tuplet")?;
                    let q = nums.get(1).copied().flatten().unwrap_or(match p {
                        2 | 4 | 8 => 3,
                        3 | 6 => 2,
                        _ if body.compound() => 3,
                        _ => 2,
                    });
                    let r = nums.get(2).copied().flatten().unwrap_or(p);
                    body.tuplet = Some((r, q as f64 / p as f64));
                }
            }
            '[' => {
                // Inline field `[K:…]`, or a chord.
                if s.get(i + 2) == Some(&':') && s.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
                    let end = s[i..].iter().position(|&x| x == ']').ok_or("unclosed inline field")?;
                    let value: String = s[i + 3..i + end].iter().collect();
                    body_field(body, s[i + 1], &value, tempo)?;
                    i += end + 1;
                    continue;
                }
                if s.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
                    return Err("numbered endings are not supported: write them out".into());
                }
                if s.get(i + 1) == Some(&'|') {
                    i += 1;
                    continue;
                }
                i += 1;
                let mut first: Option<(i32, f64)> = None;
                while i < s.len() && s[i] != ']' {
                    match read_pitch(&s, &mut i, body)? {
                        Some(m) => {
                            let len = read_length(&s, &mut i);
                            first.get_or_insert((m, len));
                        }
                        None => i += 1,
                    }
                }
                i += 1;
                let (m, len) = first.ok_or("an empty chord [ ]")?;
                let mult = read_length(&s, &mut i);
                let length_q = body.scale(len * mult * body.unit * 4.0);
                notes.push(RawNote { midi: Some(m), length_q, bar: body.bar, tie: false });
            }
            'z' | 'x' => {
                i += 1;
                let len = read_length(&s, &mut i);
                let length_q = body.scale(len * body.unit * 4.0);
                notes.push(RawNote { midi: None, length_q, bar: body.bar, tie: false });
            }
            'Z' | 'X' => return Err("multi-bar rests (Z) are not supported: write the rests out".into()),
            '-' => {
                match notes.last_mut() {
                    Some(n) if n.midi.is_some() => n.tie = true,
                    _ => return Err("a tie (-) after something that is not a note".into()),
                }
                i += 1;
            }
            '>' | '<' => {
                let mut k = 0;
                while i < s.len() && s[i] == c {
                    k += 1;
                    i += 1;
                }
                let short = 0.5f64.powi(k);
                let (this, next) = if c == '>' { (2.0 - short, short) } else { (short, 2.0 - short) };
                let last = notes.last_mut().ok_or("broken rhythm (> <) before any note")?;
                last.length_q *= this;
                body.next_factor = Some(next);
            }
            _ => match read_pitch(&s, &mut i, body)? {
                Some(m) => {
                    let len = read_length(&s, &mut i);
                    let length_q = body.scale(len * body.unit * 4.0);
                    notes.push(RawNote { midi: Some(m), length_q, bar: body.bar, tie: false });
                }
                None => return Err(format!("unexpected {c:?}")),
            },
        }
    }
    Ok(())
}

/// One lyric token.
#[derive(Clone, Debug, PartialEq)]
enum Lyric {
    Syl(Syllable),
    /// `_`, or a lone `-`: the syllable before is held over the next note.
    Hold,
    /// `*`: the next note gets no syllable.
    Skip,
    /// `|`: on to the next bar.
    Bar,
}

fn lyric_tokens(line: &str) -> Vec<Lyric> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<Lyric>, joins: bool| {
        if !cur.is_empty() {
            out.push(Lyric::Syl(Syllable { text: std::mem::take(cur), joins_next: joins }));
            true
        } else {
            false
        }
    };
    let s: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        match c {
            '%' => break,
            ' ' | '\t' => {
                flush(&mut cur, &mut out, false);
            }
            '-' => {
                if !flush(&mut cur, &mut out, true) {
                    // A hyphen after a space or another hyphen holds the word over a note.
                    out.push(Lyric::Hold);
                }
            }
            '_' => {
                flush(&mut cur, &mut out, false);
                out.push(Lyric::Hold);
            }
            '*' => {
                flush(&mut cur, &mut out, false);
                out.push(Lyric::Skip);
            }
            '|' => {
                flush(&mut cur, &mut out, false);
                out.push(Lyric::Bar);
            }
            '~' => cur.push(' '),
            '\\' if s.get(i + 1) == Some(&'-') => {
                cur.push('-');
                i += 1;
            }
            _ => cur.push(c),
        }
        i += 1;
    }
    flush(&mut cur, &mut out, false);
    out
}

/// Merges tied notes into one.
fn merge_ties(raw: &[RawNote]) -> Vec<RawNote> {
    let mut out: Vec<RawNote> = Vec::new();
    for n in raw {
        match out.last_mut() {
            Some(prev) if prev.tie && prev.midi == n.midi => {
                prev.length_q += n.length_q;
                prev.tie = n.tie;
            }
            _ => out.push(RawNote { tie: n.tie, ..n.clone() }),
        }
    }
    out
}

/// Puts the syllables of one verse on the notes.
fn align(notes: &[RawNote], tokens: &[Lyric]) -> Result<Vec<Option<Syllable>>, String> {
    let mut out = vec![None; notes.len()];
    let sung: Vec<usize> = (0..notes.len()).filter(|&k| notes[k].midi.is_some()).collect();
    let mut p = 0;
    let mut last_bar: Option<u32> = None;
    for t in tokens {
        match t {
            Lyric::Bar => {
                if let Some(b) = last_bar {
                    while p < sung.len() && notes[sung[p]].bar <= b {
                        p += 1;
                    }
                }
            }
            _ => {
                let Some(&k) = sung.get(p) else {
                    let extra = tokens.iter().filter(|t| matches!(t, Lyric::Syl(_))).count();
                    return Err(format!(
                        "the lyrics have more syllables than the line has notes ({extra} syllables, {} notes)",
                        sung.len()
                    ));
                };
                if let Lyric::Syl(s) = t {
                    out[k] = Some(s.clone());
                }
                last_bar = Some(notes[k].bar);
                p += 1;
            }
        }
    }
    Ok(out)
}

/// Reads an ABC file holding one tune. `id` names the song (the file stem, by convention).
pub fn parse(id: &str, text: &str) -> Result<Song, Vec<ParseError>> {
    let mut errors = Vec::new();
    let mut err = |line: usize, message: String| errors.push(ParseError { line, message });
    let mut titles = Vec::new();
    let (mut composer, mut origin, mut book, mut source, mut transcription) = (None, None, None, None, None);
    let (mut language, mut license) = (None, None);
    let mut notes_field = Vec::new();
    let mut words = Vec::new();
    let mut meter = Some((4, 4));
    let mut unit: Option<f64> = None;
    let mut tempo: Option<f64> = None;
    let mut tempo_field: Option<(usize, String)> = None;
    let mut key_text = String::new();
    let mut body: Option<Body> = None;
    let mut parts: Vec<String> = Vec::new();
    let mut phrases: Vec<RawPhrase> = Vec::new();
    let mut tunes = 0;
    // The last field that `+:` continues: 'w' or 'W'.
    let mut last_field = ' ';

    for (n, raw) in text.lines().enumerate() {
        let line_no = n + 1;
        let line = raw.trim_end();
        if let Some(d) = line.strip_prefix("%%") {
            let (k, v) = d.split_once(char::is_whitespace).unwrap_or((d, ""));
            match k {
                "vc-language" => language = Some(v.trim().to_string()),
                "vc-license" => license = Some(v.trim().to_string()),
                _ => {}
            }
            continue;
        }
        if line.trim().is_empty() || line.trim_start().starts_with('%') {
            continue;
        }
        let field = {
            let mut c = line.chars();
            match (c.next(), c.next()) {
                (Some(f), Some(':')) if f.is_ascii_alphabetic() || f == '+' => Some((f, line[2..].trim())),
                _ => None,
            }
        };
        let Some(b) = body.as_mut() else {
            // Header.
            let Some((f, v)) = field else {
                err(line_no, "music before the K: field (the header ends with K:)".into());
                continue;
            };
            let v = v.split(" %").next().unwrap_or(v).trim().to_string();
            match f {
                'X' => tunes += 1,
                'T' => titles.push(v),
                'C' => composer = Some(v),
                'O' => origin = Some(v),
                'B' => book = Some(v),
                'S' => source = Some(v),
                'Z' => transcription = Some(v),
                'N' => notes_field.push(v),
                'W' => {
                    words.push(v);
                    last_field = 'W';
                }
                'M' => match parse_meter(&v) {
                    Ok(m) => meter = m,
                    Err(e) => err(line_no, e),
                },
                'L' => match parse_fraction(&v) {
                    Some(u) => unit = Some(u),
                    None => err(line_no, format!("L:{v}: not a length")),
                },
                'Q' => tempo_field = Some((line_no, v)),
                'K' => {
                    let u = unit.unwrap_or_else(|| default_unit(meter));
                    if let Some((ln, q)) = &tempo_field {
                        match parse_tempo(q, u) {
                            Ok(t) => tempo = Some(t),
                            Err(e) => err(*ln, e),
                        }
                    }
                    let key = parse_key(&v).unwrap_or_else(|e| {
                        err(line_no, e);
                        KeySig([0; 7])
                    });
                    key_text = v;
                    body = Some(Body {
                        key,
                        unit: u,
                        meter,
                        bar_acc: Vec::new(),
                        bar: 0,
                        tuplet: None,
                        next_factor: None,
                    });
                }
                _ => {}
            }
            continue;
        };
        match field {
            Some(('X', _)) => {
                err(line_no, "a second tune (X:): keep one tune per file".into());
                break;
            }
            Some(('P', v)) => {
                parts.push(v.to_string());
                if let Some(p) = phrases.last_mut() {
                    p.open = false;
                }
            }
            Some(('w', v)) => match phrases.last_mut() {
                Some(p) => {
                    p.verses.push((line_no, v.to_string()));
                    last_field = 'w';
                }
                None => err(line_no, "lyrics (w:) before any music".into()),
            },
            Some(('W', v)) => {
                words.push(v.to_string());
                last_field = 'W';
            }
            Some(('+', v)) => match (last_field, phrases.last_mut()) {
                ('w', Some(p)) if !p.verses.is_empty() => {
                    let last = p.verses.last_mut().expect("checked");
                    last.1.push(' ');
                    last.1.push_str(v);
                }
                ('W', _) if !words.is_empty() => {
                    let last = words.last_mut().expect("checked");
                    last.push(' ');
                    last.push_str(v);
                }
                _ => err(line_no, "+: with nothing to continue".into()),
            },
            Some((f @ ('K' | 'L' | 'M' | 'Q'), v)) => {
                if let Err(e) = body_field(b, f, v, &mut tempo) {
                    err(line_no, e);
                }
            }
            Some(_) => {}
            None => {
                let part = parts.len().saturating_sub(1);
                let continues = phrases.last().is_some_and(|p| p.open && p.verses.is_empty());
                if !continues {
                    phrases.push(RawPhrase { part, ..RawPhrase::default() });
                    b.bar = 0;
                    b.bar_acc.clear();
                }
                let p = phrases.last_mut().expect("just pushed");
                if let Err(e) = music_line(line, b, &mut p.notes, &mut tempo) {
                    err(line_no, e);
                }
                p.open = line.trim_end().ends_with('\\');
                last_field = ' ';
            }
        }
    }
    if tunes > 1 {
        err(1, "more than one X: field: keep one tune per file".into());
    }
    if body.is_none() {
        err(text.lines().count().max(1), "no K: field (the header must end with K:)".into());
    }
    if titles.is_empty() {
        err(1, "no title (T:)".into());
    }
    let tempo_qpm = tempo.unwrap_or(100.0);
    let mut out_parts: Vec<Part> = if parts.is_empty() {
        vec![Part { name: String::new(), phrases: Vec::new() }]
    } else {
        parts.iter().map(|name| Part { name: name.clone(), phrases: Vec::new() }).collect()
    };
    for p in phrases {
        let merged = merge_ties(&p.notes);
        if merged.iter().all(|n| n.midi.is_none()) {
            continue;
        }
        let mut verses = Vec::new();
        for (ln, text) in &p.verses {
            match align(&merged, &lyric_tokens(text)) {
                Ok(v) => verses.push(v),
                Err(e) => err(*ln, e),
            }
        }
        let mut t = 0.0;
        let notes = merged
            .iter()
            .enumerate()
            .map(|(k, n)| {
                let note = Note {
                    midi: n.midi,
                    start_q: t,
                    length_q: n.length_q,
                    bar: n.bar,
                    syllables: verses.iter().map(|v| v[k].clone()).collect(),
                };
                t += n.length_q;
                note
            })
            .collect();
        let part = p.part.min(out_parts.len() - 1);
        out_parts[part].phrases.push(Phrase { notes, verses: verses.len() });
    }
    out_parts.retain(|p| !p.phrases.is_empty());
    if out_parts.is_empty() && body.is_some() {
        err(1, "no music".into());
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut titles = titles.into_iter();
    Ok(Song {
        id: id.to_string(),
        title: titles.next().unwrap_or_default(),
        other_titles: titles.collect(),
        composer,
        origin,
        book,
        source,
        transcription,
        notes: notes_field,
        language,
        license,
        meter,
        key: key_text,
        tempo_qpm,
        parts: out_parts,
        words,
    })
}

/// Reads every `*.abc` file in `dir` (not recursive), sorted by file name. Files that do not read
/// come back as (file name, errors).
pub fn load_dir(dir: &std::path::Path) -> (Vec<Song>, Vec<(String, Vec<ParseError>)>) {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|e| e == "abc"));
    files.sort();
    let (mut songs, mut bad) = (Vec::new(), Vec::new());
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let id = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read_to_string(&path) {
            Ok(text) => match parse(&id, &text) {
                Ok(s) => songs.push(s),
                Err(e) => bad.push((name, e)),
            },
            Err(e) => bad.push((name, vec![ParseError { line: 0, message: e.to_string() }])),
        }
    }
    (songs, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn midis(p: &Phrase) -> Vec<i32> {
        p.notes.iter().filter_map(|n| n.midi).collect()
    }

    #[test]
    fn keys_give_the_right_sharps_and_flats() {
        assert_eq!(parse_key("G").unwrap().0, [0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(parse_key("F").unwrap().0, [0, 0, 0, 0, 0, 0, -1]);
        assert_eq!(parse_key("Am").unwrap().0, [0; 7]);
        assert_eq!(parse_key("Ador").unwrap().0, [0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(parse_key("E phr").unwrap().0, [0; 7]);
        assert_eq!(parse_key("Bbm").unwrap().0, [0, -1, -1, 0, -1, -1, -1]);
        // Hijaz on D: D phrygian with a raised third.
        assert_eq!(parse_key("D phr ^f").unwrap().0, [0, 0, -1, 1, 0, 0, -1]);
        assert!(parse_key("H").is_err());
        assert!(parse_key("C blues").is_err());
    }

    #[test]
    fn notes_lengths_and_octaves() {
        let s = parse("t", "X:1\nT:T\nM:4/4\nL:1/8\nQ:1/4=120\nK:G\nC2 c' C, f F/2 F/ F3/2 z2 |\n").unwrap();
        let p = &s.parts[0].phrases[0];
        assert_eq!(midis(p), [60, 84, 48, 78, 66, 66, 66]);
        let lens: Vec<f64> = p.notes.iter().map(|n| n.length_q).collect();
        assert_eq!(lens, [1.0, 0.5, 0.5, 0.5, 0.25, 0.25, 0.75, 1.0]);
        assert_eq!(s.tempo_qpm, 120.0);
        assert_eq!(s.quarter_s(), 0.5);
    }

    #[test]
    fn accidentals_last_to_the_bar_line() {
        let s = parse("t", "X:1\nT:T\nL:1/4\nK:C\n^F F f | F =F _B B |\n").unwrap();
        assert_eq!(midis(&s.parts[0].phrases[0]), [66, 66, 77, 65, 65, 70, 70]);
    }

    #[test]
    fn ties_broken_rhythm_and_triplets() {
        let s = parse("t", "X:1\nT:T\nL:1/8\nK:C\nA2- A2 B>c (3def |\n").unwrap();
        let p = &s.parts[0].phrases[0];
        let lens: Vec<f64> = p.notes.iter().map(|n| (n.length_q * 1000.0).round() / 1000.0).collect();
        assert_eq!(lens, [2.0, 0.75, 0.25, 0.333, 0.333, 0.333]);
        assert_eq!(p.notes[1].start_q, 2.0);
    }

    #[test]
    fn decorations_chords_and_annotations_are_skipped() {
        let s = parse("t", "X:1\nT:T\nL:1/4\nK:C\n\"Am\"!trill!~A {g}[ceg]2 .B \"^loud\"c |\n").unwrap();
        let p = &s.parts[0].phrases[0];
        assert_eq!(midis(p), [69, 72, 71, 72]);
        assert_eq!(p.notes[1].length_q, 2.0);
    }

    #[test]
    fn lyrics_line_up_with_notes() {
        let abc = "X:1\nT:Sarı gəlin\nL:1/4\nK:Am\nA B c- c | d z e2 | e d c2 |\nw:Sa-rı gə_ lin * ay\n";
        let s = parse("sari", abc).unwrap();
        let p = &s.parts[0].phrases[0];
        // The tie makes c one note; the rest takes no syllable; `_` holds "gə" over d.
        let syl = p.syllables(0);
        let texts: Vec<Option<&str>> = syl.iter().map(|s| s.as_ref().map(|s| s.text.as_str())).collect();
        assert_eq!(texts, [Some("Sa"), Some("rı"), Some("gə"), None, Some("lin"), None, Some("ay"), None]);
        assert_eq!(p.text(0), "Sarı gə lin ay");
        assert!(syl[0].as_ref().unwrap().joins_next);
    }

    #[test]
    fn a_bar_in_the_lyrics_moves_to_the_next_bar() {
        let s = parse("t", "X:1\nT:T\nL:1/4\nK:C\nC D E F | G A B c |\nw: la | li lo\n").unwrap();
        let texts: Vec<Option<String>> =
            s.parts[0].phrases[0].syllables(0).into_iter().map(|s| s.map(|s| s.text)).collect();
        assert_eq!(texts[0].as_deref(), Some("la"));
        assert_eq!(texts[4].as_deref(), Some("li"));
        assert_eq!(texts[5].as_deref(), Some("lo"));
    }

    #[test]
    fn verses_parts_and_continued_phrases() {
        let abc = "X:1\nT:Song\nT:Other title\nC:Traditional\nO:Azerbaijan\n%%vc-language az\n%%vc-license public-domain\nL:1/4\nK:D\nP:Verse\nD E F G \\\nA B c d |\nw:one two three four five six se-ven\nw:a b c d e f g h\nP:Chorus\nd c B A |\nw:la la la la\nW:More words.\n";
        let s = parse("song", abc).unwrap();
        assert_eq!((s.title.as_str(), s.other_titles.len()), ("Song", 1));
        assert_eq!((s.language.as_deref(), s.license.as_deref()), (Some("az"), Some("public-domain")));
        assert_eq!(s.parts.len(), 2);
        let verse = &s.parts[0].phrases[0];
        assert_eq!(verse.notes.len(), 8, "the line ending with \\ continues the phrase");
        assert_eq!(verse.verses, 2);
        assert_eq!(verse.text(0), "one two three four five six seven");
        assert_eq!(verse.text(1), "a b c d e f g h");
        assert_eq!(s.parts[1].name, "Chorus");
        assert_eq!(s.words, ["More words."]);
        assert_eq!(s.range(), Some((62, 74)));
    }

    #[test]
    fn timing_starts_at_the_first_note() {
        let s = parse("t", "X:1\nT:T\nL:1/4\nQ:1/4=60\nK:C\nz C D2 |\n").unwrap();
        let p = &s.parts[0].phrases[0];
        assert_eq!(p.timed(s.quarter_s()), [(60, 0.0, 1.0), (62, 1.0, 2.0)]);
        assert_eq!(p.length_q(), 3.0);
    }

    #[test]
    fn unsupported_things_say_what_to_do() {
        let e = parse("t", "X:1\nT:T\nK:C\n|: C D E F :|\n").unwrap_err();
        assert!(e[0].message.contains("write"), "{e:?}");
        assert_eq!(e[0].line, 4);
        let e = parse("t", "X:1\nT:T\nK:C\nC D |1 E F |\n").unwrap_err();
        assert!(e[0].message.contains("not supported"), "{e:?}");
        let e = parse("t", "X:1\nT:T\nK:C\nC D E F |\nw:a b c d e f\n").unwrap_err();
        assert!(e[0].message.contains("more syllables"), "{e:?}");
        let e = parse("t", "X:1\nK:C\nC D |\n").unwrap_err();
        assert!(e.iter().any(|e| e.message.contains("no title")), "{e:?}");
        assert!(parse("t", "X:1\nT:T\nC D\n").is_err());
    }

    #[test]
    fn tempo_forms() {
        assert_eq!(parse_tempo("1/4=90", 0.125).unwrap(), 90.0);
        assert_eq!(parse_tempo("3/8=40", 0.125).unwrap(), 60.0);
        assert_eq!(parse_tempo("\"Andante\" 1/4=72", 0.125).unwrap(), 72.0);
        assert_eq!(parse_tempo("120", 0.125).unwrap(), 60.0);
    }
}
