# Teammate cursors

A VERA feature; the original game never shows where another player points.

In an online or LAN match, players who [share one start](spawn.md), and so one
base, see each other's cursor on the battlefield: the game's own arrow in their
House colour, with the player's name in a tooltip box beside it.

What such a player has selected of the base shows too, in the House colour:
the game's building bracket lines, drawn around units as well, and over units
the health bar, inside its usual white frame. An object you have selected
yourself keeps its usual look.

Untick **Teammate Cursors** on the UI Options page to turn it off. That hides
the others' cursors and selections and also stops sending yours. It is on by
default, takes effect at once and is saved with your other options
(`[VERA] TeammateCursors=` in `VERA.INI`).

## Moving the name

`VERA.INI` sets where the name box starts, in pixels from the spot pointed at.
They are counted at normal zoom, and scale with the battlefield:

```ini
[VERA]
TeammateCursorNameX=23
TeammateCursorNameY=17
```

X counts to the right and Y down; negative numbers go left and up. Each takes
-200 to 200, and the numbers above are the default. Close the game before
editing the file. It changes only what you see.

## Who sees it

- Only players who share your starting point.
- Allies with a base of their own and enemies are never sent your cursor
  or selection.
- A defeated player neither sends one nor sees one.

A cursor disappears when its player points at the sidebar, opens the in-game
menu, leaves the window or has not been heard of for two and a half seconds.

## Notes

- A selection goes out when it changes and once a second while it lasts, at
  most 440 objects of it, and fewer when more than ten others share the start.
- The position goes out at most ten times a second as a small message outside
  the lockstep, the way chat does. It cannot put a match out of sync, and it
  is not in replays or saved games.
- Lost messages are not sent again, and cursors wait while chat, beacons or
  votes are queued.
