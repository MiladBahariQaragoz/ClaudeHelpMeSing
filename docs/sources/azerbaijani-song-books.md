# Azerbaijani song books: what is in them and how to transcribe from them

The user's library has scanned Azerbaijani music books. This note records what each one holds and
how its pages are laid out, so songs can be transcribed from them for this app or any other
project (the transcriptions are plain ABC files, see `docs/song-format.md`). The scans are images
without a text layer: nothing can be copied out, and every note and word is read by eye.

## The books

| Book | Pages | What it holds | Notes |
|---|---|---|---|
| Behruz Dibazer, *Bir şirin dilə bəndəm: Azərbaycanın mahnı və təsnifləri* (Tabriz, 1385/2006) | 118 | Folk songs (mahnı) and təsnifs, one or two pages each | Cleanly engraved; the easiest to transcribe. Used for the shipped songs. |
| *Çalğı: Azərbaycan folklorik mahnıları 1* (Bülbül Məmmədov; Urmia, 2014) | 120 | Folk songs, contents on pp. 5–7 | Older plates with many trills and grace notes; hard to read at the scan's resolution. |
| *Çalğı: Azərbaycan seçilmiş mahnıları* 2, 3 and 5 (Həsən Dəmirçi; Urmia, 2014) | 191, 202, 152 | Selected songs | Same series as above. |
| *ترانه‌های خلق آذربایجان* (Folk songs of Azerbaijan) | 117 | Folk songs | Title in Persian; not yet looked at closely. |
| Həsən Dəmirçi, *Azərbaycan muğamları* | 258 | Mugham | Improvised modal music: not song material for phrase drills. |
| Musa Mirzəyev, *Naxçıvan xalq musiqisi* | 47 | Instrumental dances for piano | No words. |
| Reşit Rahmeti Arat, *Türk şivelerinin tasnifi* (1953) | 81 | Linguistics | Not music. |

## How a song page is laid out (Dibazer and the Çalğı books)

- Title in Arabic script at the top; the mode (for example *Bayatı-Qacar*) at the top right; the
  tempo word (Andante, Allegro) at the top left.
- The melody alone, as a single treble staff, with repeats, first and second endings, and a segno.
  It usually opens with an instrumental introduction.
- The word **اوخوماق** (*oxumaq*, "to sing") over a bar marks where the voice comes in; the bars
  before it are the instrumental opening.
- The words come after the music, in Azerbaijani written in Arabic script, stanza by stanza. They
  are **not** printed under the notes, so the transcriber sets the syllables to the notes.

Page numbers here are the ones printed on the pages; in the PDF of the Dibazer book a song sits
one page later (p. 83 is PDF page 84). The contents (pp. 6–9) list the songs by mode.

## Transcribing a song

1. Render the page at the scan's own resolution (300 dpi for these books):
   `pdftoppm -f <page> -l <page> -r 300 -gray -png book.pdf out`.
2. Crop each staff and enlarge it about 1.5 times; read the notes against the staff lines. Notes
   below the staff with ledger lines are easy to misread by a step: check them against the
   neighbouring notes and the bar's total length.
3. Write the sung part only, from the *oxumaq* mark on. Write repeats out (once per stanza) since
   the app's ABC reader does not take repeat signs.
4. Transliterate the words into the Azerbaijani Latin alphabet, then split them into syllables.
   Count the notes of each phrase against the syllables: where there are more notes, hold a
   syllable over the extra notes (`_`), usually on the last word of the line.
5. Record the book and page in `B:`, and in `Z:` say what was left out and that the words were set
   by the transcriber.
6. Leave out what the voice does not sing: bars of sixteenth-note runs between sung lines are
   usually the instrument answering, and ornaments (mordents, trills) are not pitch targets.
7. Run `vcoach song check`, then play each phrase in the app and compare it with a recording.

## Transcribed so far

| Song | Book, page | File |
|---|---|---|
| Ay Leyli (Bağında üzüm qaldı) | Dibazer, p. 31 | `data/songs/azerbaijani/ay-leyli.abc` |
| Gəl-gəl, hardasan | Dibazer, p. 30 | `data/songs/azerbaijani/gel-gel-hardasan.abc` |
| Əlində sazın qurbanı | Dibazer, p. 17 | `data/songs/azerbaijani/elinde-sazin-qurbani.abc` |
| Sarı bülbül | Dibazer, p. 66 | `data/songs/azerbaijani/sari-bulbul.abc` |
| Sarı gəlin | Dibazer, p. 83 | `data/songs/azerbaijani/sari-gelin.abc` |
