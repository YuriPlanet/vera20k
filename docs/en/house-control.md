# House control

A VERA feature: who plays each House can change while a match runs, and a new AI House can join it.
The original game fixes both when the match starts.

Open **Diplomacy** in a skirmish or network match. Under each House's name a line says who plays
it:

- **Player**: a person. Clicking another House's line until it says Player makes it yours; your
  old House then stands without a player.
- **Easy AI**, **Medium AI**, **Brutal AI**: the game's own computer player at that level takes
  over the House and its base, as a computer player seated at the start does (VERA AI unless the
  match turns it off), and as when a mission hands a base to the computer.
- **Nobody**: nobody gives orders; the House's units and defences still fight back.

Each click steps to the next choice. While the menu pauses the match, the line shows the choice at
once and the change runs when the match goes on. Below the last House, **+ Add AI House (enemy)**
adds a Medium AI House of a random country, at war with everybody, with an MCV on open ground far
from every base and the match's starting money; **+ Add AI House (ally)** adds one allied to you
and your allies.

A House handed to the computer plays exactly as a computer House with that base would. That
includes the original game's rule that every Construction Yard and factory of a computer House
starts the House's current choice, so a House with several yards builds several of it at once.
Whatever the old controller had in production is cancelled and refunded when the House changes
between a player (or nobody) and the computer, so neither side builds the other's queue. A new
AI level only changes the difficulty: the computer keeps its queue.

## In a network match

Each change is an ordered command that every player's game runs at the same frame, like any
order, so replays and saves keep it. A player may change only a House no other player
commands (their own, the computer's or nobody's) and take only it for themselves; observers
change nothing, and tournament games refuse both commands. A player whose House went
to the AI or to nobody stays in the match: their game keeps time with the others, but their orders
are dropped until they take a House again, and their leaving or resigning no longer touches the
House they handed away. A player who leaves (or is lost) loses the House they play then, as in the
original game. Matches whose launch hands out control grants don't offer these lines.

A game from before this feature does not know the two commands; it is another version and is
refused by the build check before the match starts ([Networking](Networking.md)).
