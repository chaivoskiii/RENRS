# Small example to test the renrs engine.

define config.name = "Eileen's Cafe"

image bg night = "#141c3a"

define e = Character("Eileen", color="#c8ffc8")
define m = Character("[name]", color="#ffc8c8")

default name = "Someone"
default affection = 0
default has_book = False
default remaining = 0

label start:
    scene bg cafeteria with fade
    play music "audio/theme.ogg" fadein 1.0 loop

    "It is a quiet afternoon in the campus cafe. {i}Too quiet.{/i}"
    pause 0.8

    show eileen happy at right with dissolve
    e "Hi! I think we don't know each other. My name is Eileen."

    menu:
        e "And you, what is your name?"

        "Marcos":
            $ name = "Marcos"
        "I prefer not to say":
            $ name = "Stranger"

    m "Nice to meet you, Eileen."
    e "Nice to meet you too, [name]."

    call conversation

    if affection >= 2:
        show eileen smile at right
        e "I had a great time. We should do it again!"
    elif affection == 1:
        e "It was nice. See you around the campus."
    else:
        e "Well... I have to go. Bye."

    hide eileen with dissolve
    stop music fadeout 1.0
    scene bg night with fade

    $ remaining = 2
    while remaining > 0:
        "There are [remaining] stops left before closing."
        $ remaining -= 1

    "End of the demo. Final affection: [affection] (half: [affection / 2])."
    return

label conversation:
    menu:
        e "What brings you here?"

        "I came to study":
            $ affection += 1
            e "What a good student! I should be studying too."
        "I am looking for a Rust book" if not has_book:
            $ affection += 2
            $ has_book = True
            e "Oh! I have one right here. You can borrow it."
        "I only came for the coffee":
            e "Ah, a person with clear priorities."

    menu:
        "Do you want to talk a bit more?"

        "Sure":
            $ affection += 1
            e "Perfect!"
        "Maybe another day":
            pass
    return
