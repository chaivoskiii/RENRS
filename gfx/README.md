# renrs-gfx

Graphical frontend (window) of [renrs](../README.md). It is a **separate crate**: the `renrs` core
still has no external dependencies, and this crate uses it as a path dependency
(`renrs = { path = ".." }`). It uses [macroquad](https://macroquad.rs) for the window, drawing and audio.

```bash
cd gfx
cargo run --release                                          # looks for game/script.rpy (see below)
cargo run --release -- ../game/script.rpy                    # without audio
cargo run --release --features audio -- ../game/script.rpy   # with audio (OGG/WAV)
cargo test                                                   # tests (they open no window)
```

On Linux, `--features audio` needs the ALSA headers to compile (`sudo apt install libasound2-dev`)
and a sound device to run. If you have no audio, compile and run without the feature.

If you give no script, it looks for, in this order, `game/script.rpy`, `../game/script.rpy` and the same next to
the executable (so double click works on Windows). On Windows, startup errors wait for a key before
the console closes, so you can read them. Script warnings (ignored `with`, unused labels…) are printed in the console at startup.

## Compile the Windows executable

On Windows with Rust installed: `cd gfx && cargo build --release --features audio` (the `.exe` is in
`gfx/target/release/renrs-gfx.exe`). It is a console application on purpose: warnings about the script and
missing images or audio appear in that window.

## Visual editor

From the launcher, **Visual editor** (or `cargo run --release -- --editor ../examples/demo`).

- Click a line to see the scene at that point. Click the text to write (**Enter** applies, **Esc** cancels).
- **▶ Try here** saves and opens the game at the `label` of the selected line.
- **Ctrl+S** saves, **Ctrl+Z** undoes. With the game open, **F5** reloads what you saved.
- **+ Dialogue / Background / Character / Options** add below the selected line.
  **Delete** removes the line and, if it opens a block, the whole block.

The preview is not exact: it only follows the current `label` and does not show animations or your own screens.
You edit variables, conditions and jumps in the code.

## Controls

| Action | Input |
|---|---|
| Continue / complete the text | click, Space or Enter |
| Fast skip | hold Ctrl (it never goes past menus) |
| Menus | mouse, ↑/↓ + Enter, or keys 1–9 |
| Roll back | Page Up or mouse wheel up |
| Quick save / quick load | F8 / F9 |
| Dialogue history | H (arrows or wheel to move) |
| Write in `renpy.input` | keyboard, Backspace deletes, Enter accepts |
| Reload script and images | F5 |
| Screenshot (in `screenshots/`) | S / F12 |
| Pause menu | Esc or right click (inside menus, it goes back) |
| Buttons of a `call screen` | mouse, ↑/↓ + Enter, or keys 1–9 |
| Full screen | F11 |

## Saving, rollback and settings

- Saves go to `<script folder>/saves/` (6 slots and the quick one). Settings go to `saves/ajustes.txt`.
  The game folder must be writable.
- It saves the current dialogue, menu or pause, with variables, `call` stack, scene, sprites and music.
- Rollback goes up to 100 steps and starts from zero when you load a game. Single sounds do not play again and
  timed pauses do not count as a step.
- The main menu takes its title from `define config.name` and, if it exists, uses the `main_menu` image as background.

## Screens and animations

- Shown screens (`show screen`) are drawn over the scene and the dialogue, also under transitions, and are
  saved with the game. Each top level element is placed by its `xalign`/`yalign`/`xpos`/`ypos` on the 1280×720 stage.
  Buttons react to the mouse (they light up) and a click on them does not advance the dialogue.
- A `call screen` waits for you: arrows ↑/↓ + Enter or keys 1–9 press its buttons. Page Up rolls back and F8/F9
  still save. A screen with `modal True` blocks clicks, Enter, skip and auto advance.
- Animations (`show eileen at center, bounce`) are calculated every frame from the moment the sprite was shown.
  When you load or roll back, an animation starts from zero. If an image is missing, the placeholder box also
  moves, scales and rotates.
- If a screen fails when it is evaluated (wrong variable type, etc.), it is not drawn and you get one warning in the console.
- Demo: `cargo run --release -- ../examples/screens`.

## Assets (relative to the script folder)

- **Images**: the ones declared with `image eileen feliz = "eileen_feliz.png"` (searched in the script folder and in
  `images/`), or a color (`image bg room = "#202040"`). Images that are not declared are found automatically in
  `images/`, like in Ren'Py: `bg cafeteria` → `images/bg cafeteria.png` or `images/bg_cafeteria.png`
  (also `.jpg`, `.jpeg`, `.webp`). `black` is built in.
  If an image is missing, a box with its name is drawn and you get a warning in the console, so you can play
  the game before you have art.
- **Audio**: `play music "audio/theme.ogg"` → `<script folder>/audio/theme.ogg`. Music repeats by default;
  `fadein`/`fadeout` fade the volume.
- **Font**: DejaVu Sans is included in its four styles (normal, bold, italic and bold italic; license in
  `assets/LICENSE_DEJAVU`). You can change it with `--font font.ttf` or by putting `gui/font.ttf` next to the script.
  Bold and italic of your own font come from `gui/font_bold.ttf`, `gui/font_italic.ttf` and
  `gui/font_bolditalic.ttf`. If they are missing, they are simulated: bold by drawing the text twice and italic by
  underlining it.

## Formatted text

`{b}`, `{i}`, `{color=#rrggbb}` (close them with `{/b}`, `{/i}`, `{/color}`), pauses `{w}` (waits for a click), `{w=1.5}`
(seconds) and `{p}` (new line and wait), and `{nw}` (moves on by itself when the writing ends). A click while the text
is being written completes it up to the next pause. The text gets smaller, from 30 to 18 px, if it does not fit in the box.
Long menu options also get smaller and, if needed, are cut with "…". With more than 7 options the buttons are lower.

## How it draws

- A virtual stage of 1280×720, scaled with black bars to any window size.
- Images should be made for that stage: the background is stretched to the stage and sprites are drawn at their size
  (scaled if they are taller than 96 % of the height), stuck to the bottom. `at left|center|right` works like
  `xalign` in Ren'Py. `show` of a tag that is already visible replaces it and keeps its layer and position.
- Transitions: `dissolve` (0.5 s) and `fade` (1 s); a click cuts them. Any other one
  (`move`, `pixellate`, ...) is replaced by `dissolve` with a warning.

## Structure

| File | What it does | Needs a window? |
|---|---|---|
| `present.rs` | State machine: engine events → scene, sprites, dialogue, menu, transitions, audio orders | no (with tests) |
| `layout.rs`, `text.rs`, `color.rs` | 16:9 stage, line wrap by ranges (keeps styles) and size fit, colors | no (with tests) |
| `app.rs` | Main and pause menus, save, load and settings | no (with tests) |
| `saves.rs`, `settings.rs` | Save files and settings | no (with tests in `app.rs`) |
| `assets.rs` | Finds image names and caches textures | only the loading |
| `screens.rs` | Layout of screens: from the evaluated view to rectangles (text is measured with a function passed in) | no (with tests) |
| `render.rs` | Drawing (backgrounds, sprites with ATL pose, screens, text box, menus, errors) | yes |
| `audio.rs` | Channels and fades (`audio` feature) | yes |
| `main.rs` | Arguments, main loop and input | yes |

## Notes

- macroquad creates a glyph atlas for each font size. The renderer uses only 10 base sizes and `font_scale`
  for the rest, so resizing the window does not make memory grow.
- `screen` and ATL: screen layout lives in `screens.rs` and animations are evaluated in the core (`renrs::atl`).
