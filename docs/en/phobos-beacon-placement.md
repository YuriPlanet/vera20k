---
layout: default
title: "Beacon placement options"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
differences:
  - With no record carrying order 1, VERA keeps the stock refusal and leaves the placement mode off; native leaves the mode byte on.
  - VERA treats order 1 as the oldest only while its slot still holds a record; native selects the slot the order names without checking it.
---

# Beacon placement options

These Phobos features are in every build and switch on with the Phobos
switch. The first lets the beacon placement key work in campaign and skirmish
games. The second turns a full House's fourth beacon into a replacement for
the oldest one instead of a refused click.

```ini
[General]                           ; rulesmd.ini
AllowBeaconHotKeyInSinglePlayer=false  ; boolean, default no
AutoRemoveEarliestBeacon=no          ; boolean, default no
```

Vanilla gates the beacon key (`BeaconPlacementCommandClass::Execute`) on
`GameMode != 0 && GameMode != 5`, so campaign and skirmish players can only
reach the mode through the sidebar's Beacon button. The button itself is not
gated, but an offline placement is silent: `PlaceBeacon`'s presentation gate
presents nothing in those two modes.

`AllowBeaconHotKeyInSinglePlayer=yes` skips the key's GameMode test, so the
key enters the placement mode offline exactly as it does online.

`AutoRemoveEarliestBeacon=yes` applies when a House already holds all three
records. Entering the placement mode then removes that House's oldest record
first, which frees a slot for the click. Both entrances share the rule, the
key and the sidebar button, because both reach `SetPlaceBeaconMode`. The
removal is a normal `DeleteBeacon`: it clears the record, redraws the radar
and, in an online game, broadcasts the deletion, so other players lose the
beacon at the same time.

The "oldest" record is a placement order Phobos keeps beside the slots: a
new record takes the highest order plus one, and a deletion closes the gap
above it. Only the local player's own House can ask for the removal.

While Phobos plays, `PlaceBeacon`'s presentation gate also drops its GameMode
test, so an offline placement answers with the beacon's help text, EVA line
and sound, as an online one does. That is not tied to either key above: it
follows the Phobos switch, as the Phobos binary patches the gate unconditionally.

Reading either key is a Phobos input and turns Phobos on for that game.
`[General] Phobos=no` keeps both off even when the section carries the keys,
and the launch setting is the outer answer. A save, a replay and every player
in an online match carry the same parsed values with the rules.

## Stock behaviour

With Phobos off, or with `AllowBeaconHotKeyInSinglePlayer=no`, the key does
nothing in campaign and skirmish games. The sidebar button still enters the
mode there and still places beacons, silently: no help text, EVA line or
sound. Three beacons per House remain the ceiling, and a fourth click is
refused without changing any earlier beacon.

With `AutoRemoveEarliestBeacon=no` the removal never runs, and a full House
keeps the stock refusal even with the other key on.

## Native sites

- The key: `BeaconPlacementCommandClass::Execute` `0x005370A0` tests the
  GameMode in its first five bytes; Phobos `AllowBeaconHotKeyInSinglePlayer`
  returns `0x005370AE` past the test. The key reaches
  `Enter_Beacon_Placement_Mode 0x00731A30`.
- The mode: `DisplayClass::SetPlaceBeaconMode 0x004AC960` returns early
  when the wanted byte already holds or a building placement is pending
  (`+0x11A8`), and calls `CanPlaceBeacon 0x00430F30` at `0x004AC9AD` only
  when it is turning the mode on.
- The removal: Phobos `AutoRemoveEarliestBeacon` hooks `0x004AC9B2`
  (described as `MouseClass_ToggleBeaconMode_AllUsed`; the address is inside
  `SetPlaceBeaconMode`). It unselects all, selects the record whose
  placement order is 1, and calls `DeleteBeacon(-1, -1)`; the search
  (`0x004311EF..0x0043121F`) is what broadcasts the deletion.
- The order: `0x430C64` (own House) and `0x430E5D` (received) record
  `max + 1`, and `0x43131B` clears the removed record's order and decrements
  the ones above it. The ally-hiding arm returns before `0x43131B`, so
  hiding a teammate's beacon leaves its order alone.
- Presentation: `PlaceBeacon`'s gate at `0x00430CD4..0x00430CF3`; Phobos
  patches `0x430CD4` to jump to `0x430CEA` with
  `DEFINE_JUMP(LJMP, 0x430CD4, 0x430CEA)`.

Source: `src/Ext/Beacon/Hooks.cpp` and `src/Ext/House/Hooks.cpp` (by
TaranDahl).

## Where VERA20K owns it

- `rules/phobos_globals.rs`: both `[General]` keys, read through
  `phobos_switch::phobos_read`.
- `app/match_runtime/beacons.rs`: the placement order beside each House's
  slots (`HouseBeacons::order`), `earliest`, and `remove_earliest_beacon`,
  which reuses the shared `delete_beacon` so the packet and radar match a
  manual deletion. `hotkey_allowed` is the key's GameMode test with the
  switch, and `placement_feedback` takes the Phobos gate removal.
- `app/input/beacon.rs`: `execute_command` reads the hotkey key,
  `set_place_beacon_mode` performs the removal between the early returns and
  the byte writes, and `EarliestBeaconRemoval` carries the session the
  broadcast needs. The sidebar button and the key both come through
  `enter_placement_mode`.
- `rules/ruleset/config_hash.rs`: both keys are part of `PhobosGlobals`,
  whose non-default values hash under the `phobos-globals-v3` tag, so a game
  that sets either carries them in the multiplayer rules digest.

## Difference from Phobos

- With no record carrying order 1, VERA keeps the stock refusal and leaves the
  placement mode off; native leaves the mode byte on, so it can show a placement
  mode that cannot place anything. The entry's own `Unselect_All` does not run
  either, so an existing selection stays.
- VERA treats order 1 as the oldest only while its slot still holds a record.
  Native selects the slot the order names without checking it, so a slot emptied
  by packet-loss drift has no record there.

## Scope and implementation

- The removal only touches the local player's House, as native reads
  `PlayerPtr`'s House. A spectator or a defeated player has no removal.
- The presentation change follows `rules.phobos()`, not either key, because
  Phobos patches the gate unconditionally. A Phobos game without the hotkey
  key therefore still presents an offline button placement.
- The order is client-local state beside the beacon records: it is not saved,
  not loaded, and never sent. A peer hears only the ordinary deletion.
- Native calls `MapClass::UnselectAll` before selecting the oldest record.
  VERA clears the beacon selection flags only; on a normal entry its own
  `unselect_all` then clears object selection, so the player sees the same
  result.

## Compatibility

- Both keys ride in `PhobosGlobals`, whose digest tag is now
  `phobos-globals-v3`. A build made before this change computes a different
  rules digest for any game that sets a non-default `PhobosGlobals` value, so
  the older side refuses the match as a rules difference.
