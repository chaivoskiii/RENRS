default health = 70

screen main_menu():
    vbox:
        xalign 0.5
        yalign 0.6
        spacing 22
        imagebutton:
            idle "gui/play.png"
            hover "gui/play_hover.png"
            action Start()
        textbutton "Settings" action ShowMenu("preferences") xalign 0.5
        textbutton "Quit" action Quit() xalign 0.5

screen say(who, what):
    vbox:
        xalign 0.5
        yalign 0.97
        spacing 6
        hbox:
            spacing 16
            text who id "who"
            textbutton "Settings" action ShowMenu("preferences") size 20
        frame:
            background "gui/panel.png"
            width 1180
            height 190
            text what id "what" width 1110 height 150 xpos 20 ypos 14

screen choice(items):
    hbox:
        xalign 0.5
        yalign 0.4
        spacing 30
        for i in items:
            textbutton i.caption action i.action size 32

screen status:
    frame:
        xalign 0.98
        yalign 0.03
        vbox:
            text "Health: [health]"
            bar value health range 100 width 240
