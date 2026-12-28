# Demo of `screen` and ATL. Play it with: renrs-gfx ../game/screens.rpy

define config.name = "Screens and animations"

image bg night = "#141c3a"
define e = Character("Eileen", color="#c8ffc8")

default coins = 0
default music_on = True

# ATL: a soft bounce that repeats, and an entrance from the left.
transform bounce:
    yoffset 0
    easeout 0.4 yoffset -24
    easein 0.4 yoffset 0
    pause 0.6
    repeat

transform enter_left:
    xalign 0.5
    alpha 0.0
    xoffset -200
    easein 0.8 alpha 1.0 xoffset 0

# A scoreboard that you always see, with buttons.
screen scoreboard:
    frame:
        xalign 1.0
        yalign 0.0
        vbox:
            text "Coins: [coins]" size 28 color "#ffe08a"
            if coins >= 3:
                text "What a fortune!"
            else:
                text "Still only a few"
            textbutton "Take one" action SetVariable("coins", coins + 1)
            textbutton "Music: [music_on]" action ToggleVariable("music_on")

# A modal window that gives back the answer with Return.
screen confirm:
    modal True
    frame:
        xalign 0.5
        yalign 0.4
        vbox:
            spacing 14
            text "Spend 3 coins?" xalign 0.5
            hbox:
                spacing 20
                xalign 0.5
                textbutton "Yes" action Return("yes")
                textbutton "No" action Return("no")

label start:
    scene bg night
    show eileen at enter_left
    show screen scoreboard
    e "Hi! Look at the top right: that scoreboard is a screen."
    e "Press 'Take one' as many times as you want. The coins are saved with your game."

    show eileen at center, bounce
    e "Now I jump and jump: that is a transform with 'repeat'."

    call screen confirm
    if _return == "yes" and coins >= 3:
        $ coins -= 3
        e "Deal. You have [coins] left."
    elif _return == "yes":
        e "You don't have enough coins ([coins])."
    else:
        e "As you wish."

    hide screen scoreboard
    e "I hid the scoreboard. End of the demo."
    return
