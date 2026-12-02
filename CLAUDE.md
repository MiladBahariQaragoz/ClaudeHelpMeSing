# Vocal Coach

A native Linux desktop vocal coach written in Rust. It listens to (and watches) the user while they
practice singing, speaking and ear training, logs everything it measures, and ships an agent-agnostic
coaching skill that reads those logs and writes practice plans back.

## Status

Phase 1 is complete (2026-11-29): tasks P1-01 to P1-29 are merged, and the end-to-end check passed.
Phase 2 (diagnosis, `docs/plan-phase2.md`) is complete (2026-11-29): P2-01 to P2-20 are merged and
the end-to-end check passed. Phase 5 (ear training, `docs/plan-phase5.md`) comes ahead of phases 3
and 4: P5-01 to P5-13 are merged (PRs #55 to #69). P5-14 was rehearsed headlessly on 2026-12-02
(the app runs the ear battery with a simulated singer; a fresh agent planned from it); its fixes
are PRs #70 to #73. Only the run with the user's voice is left (checklist in
`docs/plan-phase5.md` section 3.4). Phase 4 (art and expression, `docs/plan-phase4.md`; the body
part was dropped by the user) is built: P4-01 to P4-15 are PRs #79 to #94, rehearsed headlessly;
only the run with sound is left (section 3.6). After it, as of 2026-12-02 (all stacked, merge in
order): #95 sidebar navigation in the GNOME HIG style (`docs/ui.md`), #96 song files in ABC
notation (`vc-songs`, `docs/song-format.md`), #97 the song drill, #98 learning paths and the Paths
page (`docs/paths.md`), #99 shipped Azerbaijani and German songs and the book guide
(`docs/sources/azerbaijani-song-books.md`). Open problems are in `docs/plan.md` section 12.

Read `docs/research.md` (section 15 lists the decisions already made) and `docs/plan.md` (build
order, schemas, phase tasks, known issues) before working on anything.

GitHub: https://github.com/MiladBahariQaragoz/ClaudeHelpMeSing

## Repository decisions

- `CLAUDE.md` and `docs/` are committed to this repository (decided 2026-11-28).
- Downloaded ML models live in `models/` and are never committed.
- User recordings are never committed; only small test fixtures under `tests/fixtures/`.
- License: dual MIT OR Apache-2.0. Every crate's `Cargo.toml` uses `license = "MIT OR Apache-2.0"`.
- Audio recording defaults to on (local only); video is never stored.

## Key decisions (summary, details in docs/research.md section 15)

- Rust desktop app: `cpal` audio (native PipeWire host), `egui`/`eframe` UI, own MPM live pitch
  tracker with an octave check (`vc-dsp`) plus `pitch-core` pYIN for offline checks, `ort` for ONNX
  face models, `v4l` webcam (driver timestamps), `whisper-rs` planned for speaking (English only).
- Camera support from the first build; the app must still work fully without a camera.
- Default hardware: laptop mic + laptop speakers. Drills are call-and-response by default because
  speakers leak into the mic. AirPods are output only (their mic forces low-quality Bluetooth headset
  mode).
- The app detects the user's voice type and supports multiple singing styles.
- Speaking: presentation skills, plus optional pitch/resonance shaping.
- The coaching skill follows the Agent Skills format (`SKILL.md` + references) and relies only on
  reading files and running the `vcoach` CLI. No agent-specific install yet.
- Raw video is never stored; only face/pose landmark time series.

## Conventions

- Code, comments, docs and commit messages in English.
- Commit messages: `type: what and why` (`feat`, `fix`, `refactor`, `chore`).
- Branches: `<type>/<short-kebab-description>`; never commit directly to `main`.
- Before committing: `make check` (cargo fmt --check, clippy with `-D warnings`, tests). No CI/CD by
  decision; the local check is the gate.
- Internal crate dependencies are added only when code uses them (Cargo warns on unused ones); the
  intended crate graph is in `docs/plan.md` section 4.1.
