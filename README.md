# renrs

A visual novel engine inspired by Ren'Py, written in Rust.

**Status: 0.0.1, first version.** It is a young project: the save format and the language can
change between versions, and it only covers a part of Ren'Py.

## What is included

- `.rpy` scripts with dialogue, menus, variables, screens and animations. They are checked before they run.
- Saving, rollback, history, gallery, translations and interface themes.
- Project launcher, visual editor and export to `.zip`.
- A core with no external dependencies. The window is a separate crate in [`gfx/`](gfx/README.md).

## Getting started

You need [Rust](https://rustup.rs) 1.76 or newer. The version with audio on Linux also needs
`libasound2-dev`.

```bash
# Full demo, in a window and with sound
cd gfx
cargo run --release --features audio -- ../examples/demo
```

Without a window, from the root of the repository:

```bash
cargo run -- game/script.rpy          # play in the console
cargo run -- game/script.rpy --check  # only check the script
```

The images and audio of the demo are placeholders made by `examples/demo/make_assets.py`.

## Create your game

```bash
cargo run -- new my_game "My game"          # create the project
cargo run -- my_game                        # play in the console
cd gfx && cargo run --release -- --launcher # graphical launcher
```

A script looks like this:

```renpy
define e = Character("Eileen", color="#c8ffc8")

label start:
    e "Shall we continue?"
    menu:
        "Yes":
            e "Let's go!"
        "No":
            e "Another day."
    return
```

The **Edit code** button of the launcher uses the program in `RENRS_EDITOR`. If it is not set, it uses VS Code (`code`),
and if that is not there, it opens the folder. While the game is running, **F5** reloads the changes. New projects
are created in `~/renrs_projects` (`RENRS_PROJECTS`).

## Export

```bash
cd gfx
cargo run --release --features audio -- --export ../my_game ../exported
```

This makes a folder and a `.zip` to share. The result works on the same system where you export it:
for Windows, export from Windows.

## Documentation

- [Language reference](docs/SYNTAX.md)
- [The window: controls, assets and editor](gfx/README.md)
- [Changes](CHANGELOG.md)

## Architecture

```
.rpy ─► parser ─► AST ─► compile (flat bytecode) ─► Engine (VM) ─► Event ─► frontend
```

Modules: `atl` (transforms: data and the pose at each moment), `screen` (screens already evaluated), `parser`
(text→AST), `check` (validation), `compile` (AST→bytecode), `vm` (engine), `expr` (expressions and
interpolation) and `richtext` (text tags: frontends use it for styles and pauses).

The engine **draws nothing**: it sends events (`Say`, `Menu`, `Scene`, `Show`, `Hide`, `ShowScreen`, `HideScreen`, `CallScreen`, `Input`, `Play`, `Stop`, `Pause`, `End`).
Any frontend (console, window with wgpu/macroquad/bevy, web) only reads those events.
The graphical frontend is in a separate crate, [`gfx/`](gfx/README.md) (macroquad), so the core has no dependencies.
The state is `pc + call stack + variables`. `Engine::snapshot()` / `restore()` / `reset()` give access to it to save
and roll back: the snapshot is from the last dialogue, menu or pause, and when you restore it, that event is sent again.
Positions are saved as *label + offset + fingerprint*, so a save still loads after you edit other parts of the script.

## Contributing

Before you send a change, in the root and in `gfx/`:

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

## License

[MIT](LICENSE). The included DejaVu Sans font has [its own license](gfx/assets/LICENSE_DEJAVU).
