# The missing photo: a short story with six endings.
define config.name = "The missing photo"

define v = Character("Vera", color="#ff9fb2")
define n = Character("Nico", color="#8fd0ff")

default trust = 0
default backpack = []
default name = ""
default ending = ""
# The endings you have seen are remembered between games.
default persistent.endings = []

label start:
    play music "audio/calm.ogg" fadein 1.5
    scene bg cafe with fade
    "Five in the afternoon. The photo club exhibition opens {b}tonight{/b}."
    show vera serious at center with dissolve
    v "I have eleven photos on the wall. And one empty frame."
    v "I have been looking at it all week."
    show screen backpack
    show vera happy
    $ name = renpy.input("There is a guest list at the door. What name do you sign?", default="Alex", length=14)
    v "I am so glad you came, [name]. Will you help me fill it?"

    menu:
        v "Before we go, what do we do?"
        "Ask Nico for a roll of film":
            show vera happy at left with dissolve
            show nico happy at right with dissolve
            n "A roll of film? I have one good one left. It works well at night."
            n "On one condition: I want to see that photo."
            $ backpack.append("Night film")
            v "Deal."
            hide nico with dissolve
        "Look at her other photos together":
            $ trust += 1
            v "Most of them are streets, shadows, windows..."
            "There is not one person in any of the eleven."
            show vera surprised
            v "Wow. I did not notice."

    scene bg park with fade
    show vera happy at left with dissolve
    "The park smells of freshly cut grass."
    v "I took my first photo here. It came out blurry."

    menu:
        v "Where do I start?"
        "Tell her to photograph the first thing she notices":
            $ trust += 1
            play sound "audio/camera.ogg"
            $ backpack.append("Park photo")
            v "A child's shoe on a bench. Somebody is going to miss it."
        "Ask her to pose for you":
            show vera surprised
            v "Me? I am the one who stands behind."
            show vera happy
            v "... All right. But only one."
            $ trust += 1
            play sound "audio/camera.ogg"
            $ backpack.append("Portrait of Vera")
        "Tell her to hurry up":
            $ trust -= 1
            show vera serious
            v "When you hurry, you only get photos of the hurry."

    stop music fadeout 1.0
    scene bg rooftop with fade
    play music "audio/evening.ogg" fadein 1.5
    show vera happy at center with dissolve
    "From the rooftop you can see the whole city turning orange."
    v "Last chance. The sun does not wait."
    pause 0.6

    menu:
        v "What do you think?"
        "Take it now, with this light":
            jump ending_sunset
        "Wait for the city lights" if "Night film" in backpack:
            jump ending_night
        "Leave the frame empty":
            jump ending_empty

label ending_night:
    scene bg night with fade
    show vera happy at left with dissolve
    "The city lights up, window by window."
    show nico happy at right with moveinright
    n "You two owed me a photo."
    if trust >= 1:
        show vera surprised
        v "Don't move, you two. No... don't move, you {i}three{/i}."
        play sound "audio/camera.ogg"
        v "I set the timer. It is the first photo where I am with somebody."
        $ ending = "The twelfth"
        "{color=#ffc27a}Ending: The twelfth.{/color} The empty frame is the only one where everybody stops."
    else:
        v "Smile, Nico."
        play sound "audio/camera.ogg"
        $ ending = "City lights"
        "{color=#8fd0ff}Ending: City lights.{/color} A good photo, but she is still out of the picture."
    jump the_end

label ending_sunset:
    play sound "audio/camera.ogg"
    show vera serious
    v "That's it. Nice."
    if "Portrait of Vera" in backpack:
        show vera happy
        v "But I am going to hang the one you took of me in the park."
        $ ending = "Behind and in front"
        "{color=#ff9fb2}Ending: Behind and in front.{/color} For the first time, the photographer is on the wall."
    else:
        $ ending = "Postcard"
        "{color=#ffc27a}Ending: Postcard.{/color} Everybody says it is beautiful. Nobody stops to look at it."
    jump the_end

label ending_empty:
    show vera surprised
    v "Empty?"
    if trust >= 2:
        show vera happy
        v "With a sign: 'Saved for the next one'."
        $ ending = "Still to come"
        "{color=#8fd0ff}Ending: Still to come.{/color} You leave without a photo, and you agree to take it on Saturday."
    else:
        show vera serious
        v "I guess so. Eleven is also a number."
        $ ending = "Eleven"
        "{color=#9a93b8}Ending: Eleven.{/color} The frame stays in the storage room."
    jump the_end

label the_end:
    hide screen backpack
    stop music fadeout 2.0
    "You finished with [len(backpack)] thing(s) in the backpack."
    if ending not in persistent.endings:
        $ persistent.endings.append(ending)
    show screen album
    "You have found [len(persistent.endings)] of 6 endings."
    return
