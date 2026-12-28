define config.name = "My story"
define e = Character("Eileen", color="#f5be5a")
image bg start = "#202840"

label start:
    scene bg start
    show screen status
    e "This box, the menu and the options are made in {b}screens.rpy{/b}, without touching Rust."
    menu:
        e "Shall we continue?"
        "Sure":
            e "You chose: sure."
        "Later":
            e "You chose: later."
    return
