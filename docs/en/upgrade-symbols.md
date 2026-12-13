---
layout: default
title: "Upgrade Symbols"
lang: en
---

# Upgrade Symbols

A unit that has taken an upgrade crate shows a row of small symbols under it: a shield
for Armor, a flame for Firepower, chevrons for Speed, a crosshair for Range, bullets for
Rate of Fire, a heart for HP and a cross for Healing. A level above one (with an
[Upgrade Crate Limit](upgrade-crate-limit.md) above one) follows its symbol as a number.
When a unit gains a crate, the gained symbols rise over it for a moment at twice the size.

The symbols follow what the screen shows: your own units and the enemy units you can
see, never a unit in shroud or fog, in a transport, in a tunnel, cloaked from you or
disguised to you. Buildings show none.

They are on by default. `[VERA] UpgradeSymbols=no` in VERA.INI turns them off.

## How it works

`ObjectRecord::upgrades` carries each object's levels into the presentation frame;
`presentation::upgrade_icons` draws the rows and pop-ups as solid quads in the status
label material (no art), clipped to the tactical view. The pop-up is presentation only:
`UpgradeGains::note` compares each object's levels with the last simulation frame's. The
admission (`ui_overlays::upgrade_symbols_admitted`) is the rank insignia's plus the fog
check the status modules use.
