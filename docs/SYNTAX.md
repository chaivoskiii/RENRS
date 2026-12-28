# Language reference

What renrs supports from Ren'Py and how it is different. To get started, see the [README](../README.md).

## Supported syntax

| Item | Example |
|---|---|
| Characters | `define e = Character("Eileen", color="#c8ffc8")` |
| Variables | `default affection = 0` · `$ affection += 1` |
| Dialogue | `e "Hello"` · `"Narrator"` · interpolation `"You have [affection] points"` (`[[` = literal bracket) |
| More dialogue | `"Neighbor" "Hello"` (name on the line) · `e happy "Hello"` changes the expression if the sprite is on screen (needs `Character("E", image="eileen")`) · `extend " and more"` continues the last dialogue of the same block · `{fast}` · `window show/hide/auto` are accepted and ignored |
| Loops and random | `for x in list:` (also `range()`, texts and dictionary keys) · `renpy.random.randint(1, 6)` and `renpy.random.choice(list)` in `$`, `if`, `while`, `for` and `return` |
| More Ren'Py | `return value` (stays in `_return`) · local labels `label .end:` / `jump .end` · `a if x else b` · lists and calls on several lines · dialogue between `"""` (each paragraph is one dialogue) |
| Flow | `label`, `jump`, `call`, `return`, `pass` (a label without `return` goes on to the next one, like Ren'Py) |
| Conditions | `if` / `elif` / `else` with `and or not in == != < <= > >= + - * / // %` (`x in "text"`, `x not in "text"`) |
| While loops | `while cond:` |
| Menus | `menu:` with an optional question and options with `if` |
| Text input | `$ name = renpy.input("What is your name?", default="Alex", length=12)` · `.strip()` `.upper()` `.lower()` `.capitalize()` |
| Between games | `default persistent.endings = []` · `$ persistent.seen = True` |
| Formatted text | `{b}bold{/b}` `{i}italic{/i}` `{color=#f80}color{/color}` · pauses `{w}` `{w=1.5}` `{p}` · `{nw}` (move on alone) · `{{` = literal brace |
| Images | `scene bg room with fade`, `show eileen happy at right with dissolve`, `hide eileen` · positions `left` `center` `right` `truecenter` `top` `topleft` `topright` `offscreenleft` `offscreenright` · `zorder 2` · transitions `dissolve` `fade` `move` `moveinleft/right` `moveoutleft/right`, with optional time `dissolve(1.5)` · `with dissolve` alone on the next line applies to the previous `scene`/`show`/`hide` |
| Declare images | `image eileen happy = "eileen_happy.png"` · solid color: `image bg night = "#141c3a"` (at top level) |
| Computed target | `jump expression x` · `call expression x pass (a)` |
| Limited Python | `python:` · `init python:` (assignments, `if`, `for`, `while`) |
| NVL and voice | `Character(None, kind=nvl)` · `nvl clear` · `voice "a.ogg"` |
| Gallery | `define config.gallery = ["bg cafe"]` |
| Translations | `renrs texts <project> en` and fill in `game/tl/en.tsv` |
| Arguments | `label greet(name, times=1):` · `call greet("Ana", times=2)` (parameters last until `return`) |
| Screens | `screen scoreboard:` … `show screen scoreboard` · `hide screen scoreboard` · `call screen confirm` (see below) |
| Animations (ATL) | `transform bounce:` … `show eileen at center, bounce` (see below) |
| Pauses | `pause` (waits for a click) · `pause 1.5` (seconds) |
| Audio | `play music "file.ogg" fadein 1.0 loop`, `stop music fadeout 1.0` (options: `fadein`, `fadeout`, `loop`, `noloop`) |
| Comments | `# ...` |

Types: integers, decimals (`/` always gives a decimal; `//` is integer division), text, `True`/`False`/`None`.
Names with a dot (`define config.name = "My game"`) are saved as normal variables.

## Screens (`screen`)

```renpy
screen scoreboard:
    frame:
        xalign 1.0
        yalign 0.0
        vbox:
            text "Coins: [coins]" size 28 color "#ffe08a"
            if coins >= 3:
                text "What a fortune!"
            textbutton "Take one" action SetVariable("coins", coins + 1)

screen confirm:
    modal True
    frame:
        xalign 0.5
        yalign 0.4
        hbox:
            textbutton "Yes" action Return("yes")
            textbutton "No" action Return("no")
```

- **Show them**: `show screen scoreboard` (stays visible until `hide screen scoreboard`, and is saved with the game) or
  `call screen confirm`, which waits until a button does `Return(value)` (the value stays in `_return`) or `Jump("label")`.
- **Parameters**: `screen card(name, level=1):` and `show screen card("Vera", level=3)` (the same with `call screen`).
  The ones without a default value are required. Arguments are saved with the game.
- **Reuse**: `use panel("Title")` inserts another screen. With `use panel("Title"):` and a block, the block appears
  where `panel` has `transclude`. Buttons: `Show("card", None, "Vera")` or `Show("card", name="Vera")`.
- **Differences with Ren'Py**: a text written as an argument (`"Gold: [gold]"`) is interpolated when you pass it (in
  `show screen`, with the value at that moment). What comes in a variable is shown as it is. The used screen should
  only read game variables and its own parameters. Style properties (`xalign`, `size`...) are still fixed values:
  they cannot come from a parameter.
- **Elements**: `vbox`, `hbox`, `frame` (box with background), `text "…"`, `textbutton "…" action …`, `null` (empty
  space), and `if` / `elif` / `else` with any expression. Texts accept `[variables]`. Properties go on the same line or
  on lines below the element: `xalign`, `yalign`, `xpos`, `ypos` (an integer is pixels; between -1 and 1, a fraction),
  `spacing`, `size`, `color`, `width`, `height`. Each top level element is placed on the whole stage, like in Ren'Py.
- **Actions** (one or many: `action [SetVariable("x", 1), Return()]`): `SetVariable("var", expr)`, `ToggleVariable("var")`,
  `Show("screen")`, `Hide("screen")`, `Jump("label")`, `Return()` / `Return(value)`. Variables changed by a button are
  kept when you save or roll back. `modal True` stops the dialogue while the screen is visible.
- **Validation**: screens, labels and variables that do not exist give an error with the line and "did you mean…?". A
  `call screen` with no `Return`/`Jump` warns you that it would never end.
- **Not yet**: styles, `screen say` with `use` of engine parameters, `key`, `timer`, screen `tag`/`zorder`.

## Animations (ATL)

```renpy
transform bounce:
    yoffset 0
    easeout 0.4 yoffset -24
    easein 0.4 yoffset 0
    pause 0.6
    repeat

show eileen at center, bounce       # position + transforms, in any order
show eileen happy                   # without 'at': keeps position and animation
```

- **Properties**: `xalign`, `yalign`, `xpos`, `ypos` (integer = pixels, decimal = fraction), `xanchor`, `yanchor`,
  `xoffset`, `yoffset` (pixels), `alpha`, `zoom`, `rotate` (degrees).
- **Statements**: a property alone applies at once (`xalign 0.5`); `linear|ease|easein|easeout <seconds> prop value …`
  interpolates; `pause <s>` (or only the number); `repeat` (forever) or `repeat N` (N turns in total), always at the end.
- A transform without `repeat` stays in its last state. `show … at name` restarts the animation; `show` without `at`
  keeps it. With `move`, `moveinleft`… animations are also interpolated. Built-in positions (`left`, `center`…) work
  the same in `at`.
- **Not yet**: nested blocks (`parallel`, `block`, `choice`), `on`/events, transforms with parameters, `at` in `scene`
  and `show … :` with an inline ATL block, `knot`/`circles`, `crop`.

## Validation when loading

`Engine::from_source` (and `--check`) checks the whole script **before** it runs:

- **Errors** (with line number and, if there is a similar name, "did you mean…?"): undefined variables or characters
  (`[affection2]`, `if afection > 1`, `ee "Hello"`), badly written interpolations, text tags that are not valid or not
  closed, labels that do not exist.
- **Warnings** (`Engine::warnings()`, you can still play): `with` that does not follow a `scene`/`show`/`hide` (ignored),
  `with` on an instruction that already had a transition, labels that nobody jumps to or calls, and dialogues of more
  than 450 characters that do not fit well in the text box.
- Scripts saved with UTF-8 BOM (Windows Notepad) or with CRLF line ends are read the same way.
- Nested `call`: maximum 1000 (a clear error and not an endless recursion).

## Lists and dictionaries

```renpy
default inventory = []
default d = {"gold": 5}

label start:
    $ inventory.append("key")
    $ d["gold"] += 10
    if "key" in inventory:
        "You have [len(inventory)] thing(s) and [d['gold']] gold."
```

Not like Python: `b = a` copies the list.

## Persistent data

`persistent.*` variables belong to the player, not to one save: load, roll back or new game do not change them.

```renpy
default persistent.endings = []

label good_ending:
    if "good" not in persistent.endings:
        $ persistent.endings.append("good")
    "You have seen [len(persistent.endings)] ending(s)."
```

Without `default`, a `persistent.x` variable that the script assigns starts as `None`. They are saved in
`saves/persistente.txt`. Lines can repeat when you roll back, so check before you add to a list.

## Asking for text

`$ name = renpy.input("question", default="…", length=12)` waits until the player writes and presses Enter. The answer
is trimmed and has no braces `{}`. If it is empty, `default` is used (or `renpy.input(...) or "Alex"`). `length` goes
from 1 to 200 (40 if not given). It works in `Character("[name]")`.

## History

In the window, **H** (or **History** in the pause menu) shows what you read and chose. Move with the arrows
or the wheel. It is saved with the game and changes when you roll back. Your own screen can open it with
`ShowMenu("history")`.

## Interface themes

`game/gui.rpy` defines the look. Change a value, save and press **F5**. To create a project with a theme:
`cargo run -- new my_game "My game" light` (`night`, `light` or `pink`), or pick it in the launcher.

| Variable (`gui.`) | What it changes |
|---|---|
| `text_color`, `name_color`, `title_color` | text, names without their own color and main menu title |
| `textbox_color`, `textbox_opacity`, `textbox_height` (150–300), `textbox` | dialogue box; `textbox` is an image |
| `namebox_color`, `namebox_opacity` | name box |
| `text_size` (18–44), `name_size` (18–40) | font sizes |
| `button_color`, `button_opacity`, `hover_color`, `accent_color`, `button_text_color` | buttons |
| `button`, `button_hover` | button images (stretched to the button size) |
| `background_color` | main menu background (if there is no `main_menu` image) |

Images go in `game/` (for example `"gui/box.png"`). **Validate** warns about wrong names or values.

## Your own screens

If your project defines these screens, they replace the engine ones. There is a full example in
[`examples/interface`](../examples/interface) (`cd gfx && cargo run --release -- ../examples/interface`).

```renpy
screen choice(items):
    vbox:
        xalign 0.5
        yalign 0.4
        for i in items:
            textbutton i.caption action i.action

screen say(who, what):
    frame:
        background "gui/panel.png"
        yalign 1.0
        width 1280
        height 200
        text what width 1100 height 160

screen main_menu():
    vbox:
        xalign 0.5
        yalign 0.6
        textbutton "Play" action Start()
        textbutton "Load" action ShowMenu("load")
        textbutton "Quit" action Quit()
```

Differences with Ren'Py: there is no `style`, `ShowMenu` only accepts `"load"`, `"preferences"`, `"history"` and
`"gallery"`, `Continue()` does not exist, and the position is set with `xalign`/`yalign`/`xpos`/`ypos`. If a screen
lacks something it must have (`text what`, one button per option or `Start()`), the engine one is used and
**Validate** warns you.

## Pending (next steps)

- Something like `init python` (scripting with Rhai/Lua?)
- Screen styles, `key`, `timer`; ATL with nested blocks and events
- More options for `Character()` (today: name, `color`, `who_color`, `what_color`)
