---
layout: default
title: "Computer Takeover"
lang: en
---

# Computer Takeover

The computer can play a player's base in their place. It takes over when someone
leaves a team game, so the rest of the team isn't left a base short, and in a match
of your own you can hand your base over and take it back whenever you like.

## When a player leaves

With **Computer Takeover** on, a player who leaves or loses their connection for good
leaves their base to the computer, as long as somebody on their team still plays. VERA
AI plays it on with everything that stands there: it finishes and repairs the base,
builds an army and fights for the team. It pays a player's own prices and goes without
the extra ore it gets as an opponent. A line tells everyone, and the base shows as
**Computer** from then on.

A player who gives up but stays to watch still loses their base, and without a teammate
who still plays, a leaver's base goes as it always did. A base the computer has taken
over fights on when the last of that team is beaten and watches. Once nobody of the
team is in the match any more, not even watching, the computer lets go of it.

It is off by default. The host of a LAN room ticks it on the second page of the room's
Game Options; rooms don't save it, and every player needs a game that knows the
option. Online rooms don't offer it yet, and Quick Match plays without it. A
launcher's network match has `ComputerTakeover=yes` in `spawn.ini`'s `[Settings]`. A
save and a replay keep the setting their match started with.

## Hand over your own base

In a skirmish, open the Diplomacy page (Tab). **Your base is played by** lists you, the
three original computers and VERA AI. Pick one and close the page, and it plays your
base on from there. The three original computers play as they do in a slot of their
own, with their usual price and combat bonuses. Once no factory is left they sell
everything and attack with all they have, as they do there, so hand over a base with one.

You look on meanwhile. You see what your base and units see and can still select them,
but they take no orders from you, and they leave any path you planned for them. A
co-pilot stops too. The game speed, the options and leaving the match stay yours. Pick
**You** on the same page to play again: the computer's teams break up, its unfinished
builds are refunded, and you keep everything it built.

You can hand over only your own base, not an ally's or an enemy's, and only offline.

## How it works

`Command::HandOver` names the House and who plays it: its player, or a computer at a
level. `sim/stand_in.rs` carries it out on the same frame in every player's game, and a
leaver's base changes hands on the frame that runs their leaving, so nothing extra is
sent. The House becomes a computer's in every rule. `HouseState::stand_in` remembers the
player's name and difficulty, whether they left, and what the computer has no part in,
such as the map they explored (`HouseState::is_player_seat`).

The original game does the same for a player who leaves a modem game, and VERA follows its
order: the House loses its person, gets the highest IQ and the name Computer, its
unfinished builds are refunded, and it plans a base around its Construction Yard in which
the buildings that stand count as built. Without a Construction Yard it plays on with what
it has. Three things differ:

- each building fills one entry of the plan, where the original gives every entry of a
  type the same building and so never builds a second one;
- the computer repairs the buildings it finds, where the original only repairs what it
  builds or captures;
- the other computers don't turn on the House's team.

`GameOptions::computer_takeover` holds the match's setting. The desync hash adds it only
while it is on. LAN sends it as `body.room.options.computer_takeover`, `true` or left out.
`sim-bench --scenario skirmish --hand-over 1=vera,3000=player` plays a windowless match in
which the local base changes hands, and can record it as a replay.
