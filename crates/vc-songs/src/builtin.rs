//! The songs that ship with the app (`data/songs/<pack>/<id>.abc`), compiled in. Their ids are
//! `<pack>/<id>`.

use crate::Song;

/// (id, file text) of every shipped song, easiest first within a pack (song paths teach them in
/// this order). A test checks that this list matches the files.
const SONGS: [(&str, &str); 9] = [
    ("german/alle-meine-entchen", include_str!("../../../data/songs/german/alle-meine-entchen.abc")),
    ("german/haenschen-klein", include_str!("../../../data/songs/german/haenschen-klein.abc")),
    ("german/bruder-jakob", include_str!("../../../data/songs/german/bruder-jakob.abc")),
    ("german/stille-nacht", include_str!("../../../data/songs/german/stille-nacht.abc")),
    ("azerbaijani/sari-bulbul", include_str!("../../../data/songs/azerbaijani/sari-bulbul.abc")),
    (
        "azerbaijani/elinde-sazin-qurbani",
        include_str!("../../../data/songs/azerbaijani/elinde-sazin-qurbani.abc"),
    ),
    ("azerbaijani/ay-leyli", include_str!("../../../data/songs/azerbaijani/ay-leyli.abc")),
    ("azerbaijani/sari-gelin", include_str!("../../../data/songs/azerbaijani/sari-gelin.abc")),
    ("azerbaijani/gel-gel-hardasan", include_str!("../../../data/songs/azerbaijani/gel-gel-hardasan.abc")),
];

/// Every shipped song, in pack order.
pub fn songs() -> Vec<Song> {
    SONGS
        .iter()
        .map(|(id, text)| crate::abc::parse(id, text).unwrap_or_else(|e| panic!("shipped song {id}: {e:?}")))
        .collect()
}

/// A shipped song by id (`german/haenschen-klein`).
pub fn find(id: &str) -> Option<Song> {
    SONGS.iter().find(|(i, _)| *i == id).and_then(|(i, text)| crate::abc::parse(i, text).ok())
}

/// A song by id: a shipped one, else `<user_songs>/<pack>/<id>.abc` (the data folder's `songs/`).
pub fn find_in(id: &str, user_songs: Option<&std::path::Path>) -> Result<Song, String> {
    if let Some(s) = find(id) {
        return Ok(s);
    }
    let Some(dir) = user_songs else { return Err(format!("no song {id}")) };
    let path = dir.join(format!("{id}.abc"));
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("no song {id} (looked for {})", path.display()))?;
    crate::abc::parse(id, &text).map_err(|e| {
        let first = e.first().map_or(String::new(), |e| e.to_string());
        format!("{} cannot be read: {first}", path.display())
    })
}

/// Every song: the shipped ones, then the user's (`<user_songs>/<pack>/*.abc`), with the user's
/// files that do not read as (path, first problem).
pub fn all(user_songs: Option<&std::path::Path>) -> (Vec<Song>, Vec<(String, String)>) {
    let mut songs = songs();
    let mut bad = Vec::new();
    let Some(dir) = user_songs else { return (songs, bad) };
    let mut packs: Vec<_> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    packs.sort();
    for pack in packs {
        let name = pack.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        let (found, errors) = crate::abc::load_dir(&pack);
        for mut s in found {
            s.id = format!("{name}/{}", s.id);
            if !songs.iter().any(|x| x.id == s.id) {
                songs.push(s);
            }
        }
        for (file, e) in errors {
            bad.push((format!("{name}/{file}"), e.first().map_or(String::new(), |e| e.to_string())));
        }
    }
    (songs, bad)
}

/// The ids of the shipped songs.
pub fn ids() -> Vec<&'static str> {
    SONGS.iter().map(|(id, _)| *id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_song_file_is_listed_and_reads() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/songs");
        let mut on_disk = Vec::new();
        for pack in std::fs::read_dir(&root).unwrap().filter_map(Result::ok) {
            if !pack.path().is_dir() {
                continue;
            }
            for f in std::fs::read_dir(pack.path()).unwrap().filter_map(Result::ok) {
                let p = f.path();
                if p.extension().is_some_and(|e| e == "abc") {
                    let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
                    on_disk.push(format!("{}/{stem}", pack.file_name().to_string_lossy()));
                }
            }
        }
        on_disk.sort();
        let mut listed: Vec<String> = ids().into_iter().map(String::from).collect();
        listed.sort();
        assert_eq!(listed, on_disk, "builtin::SONGS must list every data/songs/<pack>/<id>.abc");
        for s in songs() {
            assert!(s.license.as_deref() == Some("public-domain"), "{} must be public domain to ship", s.id);
            assert!(s.language.is_some(), "{} has no %%vc-language", s.id);
            for (_, ph) in s.phrases() {
                assert!(ph.verses >= 1, "{}: every phrase needs its words", s.id);
            }
        }
    }
}
