//! Learning paths: ordered lessons, each a short plan run like the coach's plans.
//!
//! A path file (`data/paths/<id>.toml`) either lists its lessons, each with plan blocks, or names a
//! song pack (`songs = "german"`), whose lessons are made from the songs: for every song, each
//! phrase sung along with the reference and then alone, the phrases in pairs, then the whole song.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use vc_songs::Song;

/// Phrases per lesson of a song (they are then sung together once).
const PHRASES_PER_LESSON: usize = 2;
/// Most phrases sung in one take of the whole-song lesson.
const WHOLE_CHUNK: usize = 4;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PathFile {
    id: String,
    title: String,
    summary: String,
    #[serde(default)]
    lessons: Vec<LessonFile>,
    /// A song pack whose songs make the lessons.
    #[serde(default)]
    songs: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LessonFile {
    title: String,
    summary: String,
    blocks: Vec<toml::Value>,
}

/// A path, its lessons resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct LearningPath {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub lessons: Vec<Lesson>,
}

/// One lesson: what it is about and its plan blocks (as plan JSON).
#[derive(Clone, Debug, PartialEq)]
pub struct Lesson {
    pub title: String,
    pub summary: String,
    pub blocks: Vec<Value>,
}

const BUILTIN: [(&str, &str); 3] = [
    ("voice-basics.toml", include_str!("../../../data/paths/voice-basics.toml")),
    ("songs-azerbaijani.toml", include_str!("../../../data/paths/songs-azerbaijani.toml")),
    ("songs-german.toml", include_str!("../../../data/paths/songs-german.toml")),
];

/// The shipped paths, with song-pack lessons made from `songs` (every song available: shipped and
/// the singer's own).
pub fn builtin(songs: &[Song]) -> Vec<LearningPath> {
    BUILTIN
        .iter()
        .map(|(file, text)| parse(text, songs).unwrap_or_else(|e| panic!("built-in path {file}: {e}")))
        .collect()
}

/// Paths for the singer's own song packs that no shipped path covers (`my` → "My songs", `hits` →
/// "World hits").
pub fn for_user_packs(songs: &[Song], covered: &[LearningPath]) -> Vec<LearningPath> {
    let mut packs: Vec<&str> = songs.iter().filter_map(|s| s.id.split_once('/').map(|(p, _)| p)).collect();
    packs.dedup();
    packs.sort();
    packs.dedup();
    packs
        .into_iter()
        .filter(|p| !covered.iter().any(|c| c.id == format!("songs-{p}")))
        .map(|p| {
            let title = match p {
                "my" => "My songs".to_string(),
                "hits" => "World hits".to_string(),
                _ => format!("Songs: {p}"),
            };
            LearningPath {
                id: format!("songs-{p}"),
                title,
                summary: "Your own songs, learned line by line.".into(),
                lessons: song_lessons(songs.iter().filter(|s| s.id.starts_with(&format!("{p}/")))),
            }
        })
        .collect()
}

/// Reads a path file.
pub fn parse(text: &str, songs: &[Song]) -> Result<LearningPath, String> {
    let f: PathFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut lessons = Vec::new();
    for l in f.lessons {
        let blocks = l
            .blocks
            .into_iter()
            .map(|b| serde_json::to_value(b).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        lessons.push(Lesson { title: l.title, summary: l.summary, blocks });
    }
    if let Some(pack) = &f.songs {
        let prefix = format!("{pack}/");
        lessons.extend(song_lessons(songs.iter().filter(|s| s.id.starts_with(&prefix))));
    }
    Ok(LearningPath { id: f.id, title: f.title, summary: f.summary, lessons })
}

fn song_block(song: &str, phrase: usize, phrases: usize, reps: u32, along: bool) -> Value {
    let mut params = json!({"song": song, "phrase": phrase});
    if phrases > 1 {
        params["phrases"] = json!(phrases);
    }
    if along {
        params["along"] = json!(true);
    }
    json!({"drill_id": "song", "reps": reps, "params": params})
}

/// The lessons that teach `songs`, a song at a time.
pub fn song_lessons<'a>(songs: impl Iterator<Item = &'a Song>) -> Vec<Lesson> {
    let mut out = Vec::new();
    for s in songs {
        let n = s.phrases().count();
        if n == 0 {
            continue;
        }
        let texts: Vec<String> = s.phrases().map(|(_, p)| p.text(0)).collect();
        let mut first = 1;
        while first <= n {
            let last = (first + PHRASES_PER_LESSON - 1).min(n);
            let mut blocks = Vec::new();
            for p in first..=last {
                blocks.push(song_block(&s.id, p, 1, 2, true));
                blocks.push(song_block(&s.id, p, 1, 3, false));
            }
            if last > first {
                blocks.push(song_block(&s.id, first, last - first + 1, 2, false));
            }
            let which =
                if last > first { format!("lines {first}–{last}") } else { format!("line {first}") };
            out.push(Lesson {
                title: format!("{}: {which}", s.title),
                summary: format!("“{}”", texts[first - 1]),
                blocks,
            });
            first = last + 1;
        }
        if n > 1 {
            let mut blocks = Vec::new();
            let mut p = 1;
            while p <= n {
                let len = WHOLE_CHUNK.min(n - p + 1);
                blocks.push(song_block(&s.id, p, len, 2, false));
                p += len;
            }
            out.push(Lesson {
                title: format!("{}: the whole song", s.title),
                summary: "Every line in order, a few at a time.".into(),
                blocks,
            });
        }
    }
    out
}

impl Lesson {
    /// The lesson as a plan (`plan_id` `path-<path id>-<k>`), for [`crate::plan::parse`].
    pub fn plan_json(&self, path_id: &str, index: usize, written_at: &str) -> String {
        json!({
            "schema_version": 1,
            "plan_id": format!("path-{path_id}-{}", index + 1),
            "written_by": "vocal-coach-paths",
            "written_at": written_at,
            "focus": self.title,
            "blocks": self.blocks,
        })
        .to_string()
    }
}

/// Lessons finished, by path id: lesson index (0-based) → when (RFC 3339).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, Deserialize)]
pub struct Progress {
    #[serde(default)]
    pub done: BTreeMap<String, BTreeMap<usize, String>>,
}

impl Progress {
    /// `<data>/paths/progress.json`; empty when missing or unreadable.
    pub fn load(data: &Path) -> Self {
        std::fs::read_to_string(Self::file(data))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data: &Path) -> std::io::Result<()> {
        let f = Self::file(data);
        if let Some(dir) = f.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = f.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, f)
    }

    fn file(data: &Path) -> std::path::PathBuf {
        data.join("paths").join("progress.json")
    }

    pub fn is_done(&self, path: &str, lesson: usize) -> bool {
        self.done.get(path).is_some_and(|m| m.contains_key(&lesson))
    }

    pub fn mark_done(&mut self, path: &str, lesson: usize, when: &str) {
        self.done.entry(path.to_string()).or_default().insert(lesson, when.to_string());
    }

    /// The first lesson of `p` not done yet.
    pub fn next(&self, p: &LearningPath) -> Option<usize> {
        (0..p.lessons.len()).find(|&k| !self.is_done(&p.id, k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_lesson_is_a_valid_plan() {
        let songs = vc_songs::builtin::songs();
        let paths = builtin(&songs);
        assert!(paths.iter().any(|p| p.id == "voice-basics"));
        for p in &paths {
            assert!(!p.lessons.is_empty(), "{} has no lessons", p.id);
            for (k, l) in p.lessons.iter().enumerate() {
                let text = l.plan_json(&p.id, k, "2026-12-02T10:00:00+01:00");
                if let Err(e) = crate::plan::parse(&text) {
                    panic!("{} lesson {} ({}): {e:?}", p.id, k + 1, l.title);
                }
            }
        }
    }

    #[test]
    fn a_song_is_taught_line_by_line_then_whole() {
        let song = vc_songs::builtin::find("german/haenschen-klein").unwrap();
        let lessons = song_lessons(std::iter::once(&song));
        let titles: Vec<&str> = lessons.iter().map(|l| l.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Hänschen klein: lines 1–2", "Hänschen klein: lines 3–4", "Hänschen klein: the whole song"]
        );
        // Each line along, then alone; then both together.
        let first = &lessons[0].blocks;
        assert_eq!(first.len(), 5);
        assert_eq!(first[0]["params"]["along"], json!(true));
        assert_eq!(first[4]["params"]["phrases"], json!(2));
        assert_eq!(lessons[2].blocks[0]["params"]["phrases"], json!(4));
    }

    #[test]
    fn progress_is_kept_per_lesson() {
        let dir = std::env::temp_dir().join(format!("vc-paths-{}", std::process::id()));
        let songs = vc_songs::builtin::songs();
        let p = &builtin(&songs)[0];
        let mut pr = Progress::load(&dir);
        assert_eq!(pr.next(p), Some(0));
        pr.mark_done(&p.id, 0, "2026-12-02T10:00:00+01:00");
        pr.save(&dir).unwrap();
        let back = Progress::load(&dir);
        assert!(back.is_done(&p.id, 0));
        assert_eq!(back.next(p), Some(1));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_singers_own_packs_get_a_path() {
        let mine =
            vc_songs::abc::parse("my/lullaby", "X:1\nT:Lullaby\nL:1/4\nK:C\nC D E2 |\nw:la la la\n").unwrap();
        let songs = vec![mine];
        let paths = for_user_packs(&songs, &[]);
        assert_eq!(paths.len(), 1);
        assert_eq!((paths[0].id.as_str(), paths[0].title.as_str()), ("songs-my", "My songs"));
        assert_eq!(paths[0].lessons.len(), 1, "one line: no whole-song lesson");
    }
}
