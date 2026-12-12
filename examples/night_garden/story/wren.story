// Wren, the lantern keeper, by the fire. What she says follows the quest:
// $quest is "unasked", "hunting", "slain" or "done" (set by the game).
// The game's functions: hp(), max_hp(). Its commands: <<deed hunt>>,
// <<deed thanks>>, <<heal>>; <<quest id stage>> writes the journal.
// Each line is named (#line:id) for translation.

title: Wren
---
<<if $quest == "hunting">>
    <<jump Hunting>>
<<elseif $quest == "slain">>
    <<jump Slain>>
<<elseif $quest == "done">>
    Wren: Look at them burn. The meadow's ours again. Thank you, traveller. #line:done
    <<stop>>
<<endif>>
<<if visited_count("Wren") > 1>>
    Wren: Back again. The fire's still lit, and the lanterns are still dark. #line:again
<<else>>
    Wren: Evening, traveller. Sit by the fire if you like; it's the only light left. The lanterns down the meadow went out, one by one, three nights ago. #line:evening
<<endif>>
<<jump Ask>>
===

title: Ask
---
-> What put them out? #line:ask_what
    <<jump Wolf>>
-> Why keep a fire up here? #line:ask_fire <<if not visited("Fire")>>
    <<jump Fire>>
-> I'll be on my way. #line:bye
===

title: Fire
---
Wren: Someone has to. The stones remember who kept the light. So do I. #line:fire
<<jump Ask>>
===

title: Wolf
---
Wren: A shade-wolf. It came up with the fog. Where it walks the flames shrink and die. It hates fire, but it's hungry enough not to care any more. #line:wolf
-> I'll drive it off. #line:take
    <<deed hunt>>
    <<quest wolf asked>>
    Wren: Then swing that lantern of yours at it: fire bites a shade. Watch it, though. When it crouches and its eyes flare, it's about to spring: step aside, then strike while it stands winded. It dens in the west meadow. #line:advice
-> Not my trouble. #line:refuse
    Wren: No. Not yet, anyway. The fire will be here if you change your mind. #line:not_yet
===

title: Hunting
---
<<if hp() < max_hp()>>
    Wren: You're hurt. Sit a moment; let me see to that. #line:mend
    <<heal>>
<<endif>>
Wren: It's still out there. I can hear it at the edge of the light. #line:still
-> How do I fight it? #line:how
    Wren: Wait for it. It crouches, its eyes flare, and it springs. Step back, or take the bite, and while it stands winded, strike. Four good blows should do. If it gets the better of you, you'll wake here by the fire. #line:how_answer
-> Back to it, then. #line:back_to_it
===

title: Slain
---
Wren: The meadow's gone quiet... You did it. Look: the fog's lifting off the trail. #line:quiet
-> It came apart in sparks. #line:sparks
    <<deed thanks>>
    <<quest wolf done>>
    Wren: Then the light's taken it back. I'll go down and light the lanterns. Rest by the fire a while; you've earned it. #line:light
===
