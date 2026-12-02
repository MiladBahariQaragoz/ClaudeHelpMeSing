# Song files

Songs are learned phrase by phrase: hear a line, sing it back, then sing along, then sing the
whole part. A song is one [ABC notation](https://abcnotation.com/wiki/abc:standard:v2.1) file
(`*.abc`, UTF-8), so the same files open in other tools (abcjs, EasyABC, abc2midi, MuseScore's
importer) and can be reused by other projects. The `vc-songs` crate reads them into a plain data
model (song → parts → phrases → notes with a syllable per verse) that serializes to JSON.

## Where they live

- `data/songs/<pack>/<song-id>.abc`: the songs that ship with the app, in packs (`azerbaijani`,
  `turkish`, `german`, …). The file stem is the song's id.
- `<data folder>/songs/<pack>/<song-id>.abc`: the user's own songs, in the same format. Use these
  for songs that cannot be shipped (current hits): the user writes or imports the melody and lyrics
  from their own sheet music.

## A song

```abc
X:1
T:Example song
T:Another title
C:Traditional
O:Azerbaijan
B:The book it was taken from
S:page 12, song 5
Z:Transcribed from the scan; check by ear
N:Anything worth knowing
%%vc-language az
%%vc-license public-domain
M:6/8
L:1/8
Q:3/8=60
K:Am
P:Verse
E2 A A2 B | c3 B2 A |
w:Sa-rı gə-lin, gə-lin
w:(second verse, same notes)
P:Chorus
c2 B A2 G | A6 |
w:a-man, a-man
W:Further stanzas as plain text.
```

### Header

| Field | Meaning |
|---|---|
| `X:` | Tune number. One tune per file. |
| `T:` | Title; further `T:` lines are other titles (spellings, translations). |
| `C:` | Composer, or `Traditional`. |
| `O:` `B:` `S:` | Origin, book, and where in it. |
| `Z:` | Who transcribed it and how sure the transcription is. |
| `N:` | Notes. |
| `%%vc-language` | ISO 639 code of the lyrics: `az`, `tr`, `de`, `en`, … |
| `%%vc-license` | `public-domain`, or `private` for songs the user keeps for themselves. |
| `M:` `L:` `Q:` | Meter, unit note length, tempo (`Q:1/4=90`). |
| `K:` | Key; ends the header. Modes (`Ador`, `D phr`) and extra accidentals (`K:D phr ^f` for a hijaz scale) are allowed. |

### Body

- **Every line of music is one phrase**, the unit a singer learns in one go. End a line with `\`
  to continue the phrase on the next line.
- `P:` starts a part (verse, chorus, a section of a mahnı).
- `w:` under a line of music gives its lyrics, one syllable per note: `Sa-rı` splits a word
  into syllables, `_` holds the syllable before over the next note, `*` leaves a note without a
  syllable, `|` jumps to the next bar, `~` joins two words under one note. Each further `w:` line
  under the same music is another verse sung to it.
- Notes joined by a tie (`c2-c`) are one sung note and take one syllable. Rests take none.
- `W:` lines hold words printed after the tune (stanzas not lined up with notes).

Not supported, with an error that says so: repeat signs and numbered endings (write the repeat
out, so every line is sung once, in order), multi-bar rests (`Z`), microtonal accidentals.

## Checking a file

`vcoach song check <file.abc>` lists the problems with line numbers, and `vcoach song show
<file.abc>` prints each phrase's notes with its syllables, so a transcription can be checked
before it is sung. The app can play any phrase to check it by ear.

## Copyright

Ship only songs whose melody and words are in the public domain: traditional songs (folk songs
with no known author), and songs whose authors died more than 70 years ago. A transcription made
from a book is the transcriber's own reading of a traditional melody; name the book in `B:` and
`S:` all the same. Songs under copyright (current hits) are never shipped; the user adds them to
their own data folder from sheet music they have.
