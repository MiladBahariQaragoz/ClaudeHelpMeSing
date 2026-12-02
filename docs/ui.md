# The app's layout

The window follows the [GNOME Human Interface Guidelines](https://developer.gnome.org/hig/)
(libadwaita) rather than a layout of its own, so it behaves like other desktop apps:

- **Navigation split view**: a sidebar of pages on the left, the open page beside it. The
  microphone's state, its level and its name sit at the foot of the sidebar on every page.
- **Pages**: Today (the coach's plan, or a status page with what to do when there is none),
  Paths (step-by-step courses, each lesson a row with a Start button; see `docs/paths.md`),
  Exercises (every drill, grouped, each a row with a Start button), Free singing (the pitch lane and
  the note readout), Settings (microphone, room, sound, camera, and the technical numbers folded
  under *Technical details*).
- **Preferences groups and boxed lists**: a page is a column of groups; a group is a heading and a
  bordered list of rows; a row is a title, a subtitle and one control at the end
  (`theme::group`, `theme::row`).
- **Status pages** for empty states (`theme::status_page`).
- **One main action per view**: only it is dark (`theme::primary_button`); every other control is
  neutral and outlined. Captions are in sentence case.
- **An open exercise fills the window** (pitch lane and the exercise's card). The sidebar waits
  until it is closed (Esc), so a take is never lost by switching pages.

Icons are [Phosphor](https://phosphoricons.com/) (regular), from the font in
`crates/vc-app/assets/fonts/`.

## Checking the layout

`cargo test -p vc-app app::tests` clicks through the pages headlessly (egui_kittest). To look at
them, render screenshots offscreen (no desktop capture):

```sh
VC_UI_SHOTS=/tmp/vc-shots cargo test -p vc-app ui_screenshots -- --ignored
```
