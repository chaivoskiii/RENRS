# A column with a title that you can use again: the title comes as an argument and the content
# comes in with `transclude`.
screen section(title):
    vbox:
        spacing 4
        text title size 20 color "#ffc27a"
        transclude

# What you carry, at the top right.
screen backpack():
    frame:
        xalign 0.98
        yalign 0.04
        use section("Backpack"):
            for item in backpack:
                text item size 24
            if not backpack:
                text "(empty)" size 22 color "#9a93b8"

# The endings you have seen in any game, at the top left.
screen album(total=6):
    frame:
        xalign 0.02
        yalign 0.04
        use section("Endings: [len(persistent.endings)] of [total]"):
            for seen in persistent.endings:
                text seen size 22
