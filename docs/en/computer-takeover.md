---
layout: default
title: "Computer Takeover"
lang: en
---

# Computer Takeover

The computer can play a player's base in their place. It takes over when someone
leaves a team game, so the rest of the team isn't left a base short. Online it also plays
for whoever drops out, until they are back. And in a match of your own you can hand your
base over and take it back whenever you like.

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

It is off by default. A room's host ticks it on the second page of the room's Game
Options, or under More Options in the launcher. Rooms don't save it, and every player
needs a game that knows the option. Quick Match plays without it, and online games with
it are unranked. A launcher's network match outside a room has `ComputerTakeover=yes` in
`spawn.ini`'s `[Settings]`. A save and a replay keep the setting their match started with.

## In online rooms

An online match plays on while someone is away. The computer steps in for them until they
are back, with or without a teammate, and lines tell everyone what happens:

- **Dropping out.** Once a player's game has been silent for about half a minute, the
  computer plays their base. A shorter loss of the connection changes nothing.
- **Coming back.** The player's game first runs through what it missed. Then the base is
  theirs again, with all the computer built and lost, and its unfinished builds are
  refunded. A game that only lost its connection does this by itself. After a crash,
  choose **Reconnect to Match** in the launcher on the same computer.
- **Quitting.** In a match started from the launcher, quitting or closing the window hands
  the base over at once, and the player can still return with **Reconnect to Match**. The
  box that asks whether to quit says so. The way back closes when the match ends or the
  player joins another room or Quick Match. The last person there ends the match by
  quitting. A match started from the game's own lobby has no such way back, so there
  quitting is leaving for good.
- **A base in trouble.** The computer never gives up a base its player may come back to:
  it doesn't sell everything for one last attack, as it might with its own. If the base
  can't pay for a refinery or a miner it needs, the computer may sell other buildings for
  one, but not the Construction Yard, power plants, refineries or war factories.
- **Staying away.** After ten minutes the player is out of the match, as in every online
  game. The computer keeps the base if somebody on their team still plays. Otherwise the
  base is destroyed.

Players who share a base play on for each other, so the computer takes over only when none
of them is there. Any of them can leave and return in the same ways. The half minute is
counted at the speed the match started with.

## Hand over your own base

In a skirmish, open the Diplomacy page (Tab). **Your base is played by** lists you, the
three original computers and VERA AI. Pick one and close the page, and it plays your
base on from there. The three original computers play as they do in a slot of their
own, with their usual price and combat bonuses. None of the four gives your base up. As
online, it may sell a building for a refinery or a miner, but never everything for one
last attack.

You look on meanwhile. You see what your base and units see and can still select them,
but they take no orders from you, and they leave any path you planned for them. A
co-pilot stops too. The game speed, the options and leaving the match stay yours. Pick
**You** on the same page to play again: the computer's teams break up, its unfinished
builds are refunded, and you keep everything it built.

You can hand over only your own base, not an ally's or an enemy's, and only offline.

## How it works

`Command::HandOver` names the House and who plays it: its player, or a computer at a
level. `sim/stand_in.rs` carries it out on the same frame in every player's game, and a
leaver's base changes hands on the frame that runs their leaving. The House becomes a
computer's in every rule. `HouseState::stand_in` remembers the player's name and
difficulty, whether they left, and what the computer has no part in, such as the map they
explored (`HouseState::is_player_seat`).

Online the relay orders the match and plays on without a player who is silent, but no game
can tell from the match alone who that is. So with the setting on every player's game
signs, every three seconds of play, that its player is there and how far it has come
(`Command::Presence`). The orders reach every game on the same frame, and so does what
follows: a House none of whose players signed in the last 30 seconds goes to the computer,
and a sign from a game no more than 3 seconds behind the match gives it back. A player who
leaves for now says so in the same order, and is missed at once. A game started again
doesn't sign until it has caught up, and a LAN game never does: it waits for a silent
player and then drops them.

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
while it is on. A room sends it as `computer_takeover: true` among its launch options, or
leaves it out ([Networking](Networking.md#room-rules)). The lobby's part is under
[Computer Takeover](lobby-protocol.md#computer-takeover) in its protocol, the launcher's
under [Coming back](spawn.md#coming-back).
`sim-bench --scenario skirmish --hand-over 1=vera,3000=player` plays a windowless match in
which the local base changes hands, and can record it as a replay.
