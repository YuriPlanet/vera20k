# Player save compatibility

The stock desktop game supports player saves from v0.3.8 onward. A matching
save goes through the ordinary loader. A save in a supported older layout is
converted to this build's layout in memory when loaded, so Load works directly
and the original file is left untouched; the next ordinary save writes the
current layout. Convert remains available in either load menu to write a
separate upgraded slot: the save dialog opens with the empty slot selected and
the original description ready to edit. Use it to create a new slot, or select
a compatible save and confirm the overwrite. Older saves stay visible for
reference. Conversion backs up the original and selects the result in the
load list. After confirming an overwrite during conversion, the previous
contents of the destination slot can be recovered from
`saves/backups/replaced/`.

The saved-game list appends the save's recorded build version after the
description (for example `(v0.5.3)`). New saves and saves written by Convert
record the version of the build that wrote them in the snapshot header. Older
saves without that field fall back to the release mapped to their layout, and
this build's own layout shows this build's version. The label is display-only
and is not saved in the description. `build_version` records the game build
only; a mod's name and version are not stored. A save from a modded game
carries its processed rules, including the extension switches and inputs the
match ran with, and ordinary Wasm module slots carry their saved module binary
and state, so restoring uses that saved module code instead of the currently
installed `rules.wasm`. The installed mod still has to provide the matching
resources the load binds (fixed ART is checked against the save), so load a
modded save with the same mod and assets.

Loading requires the resources used by the save. Ordinary single-player loads
use the save's retained processed rules; the recorded rules digest is
provenance, so a build that computes a different digest still loads the save
and logs a warning. The offline cheat profile keeps its exact digest check.
Converted saves record `CONVERTED_RULES_HASH`; their next ordinary save records
the current digest. A save from a modded game should be loaded or converted
with the same mod installed.

A loaded game keeps its crates. gamemd's player load clears every CRATE and
WCRATE overlay (`CellClass::Load`) and empties all crate slots (Map's no-init
constructor), so the map's crates are gone and their slots never regenerate;
only a trigger's or a `CrateBeneath=` building's crate can appear again. Ares
skips both; VERA does so in every game, without a switch (the `0x483BF1` row
of [Ares bug fixes](ares-bugfixes.md)). A file an older build wrote holds its
crates and loads with them, unless that game had itself been loaded before
the older build saved it: the old load had already emptied it.

As with Phobos, a load also keeps the game mode options, which gamemd can
corrupt (Phobos P001, such as Build Off Ally), and a teleporting unit's
warp-in timer, which gamemd's load clears (P103, the Chrono Legionnaire).

## Changing the save format

Compare the source and target with `snapshot-layout --describe` to see the
saved fields, types and enum variant order. Review their meaning too,
since adjacent releases can share both the layout ID and description.
A change to the rules digest needs no conversion step: ordinary single-player
loads keep the save's retained processed rules even when the current digest
differs, and converted saves carry `CONVERTED_RULES_HASH`.

Every save layout has one `Writer` entry in `HISTORY` in
[the save history](../../src/sim/snapshot/migration/history.rs). It names
the layout it was built on, what it added, and what an added field reads as
in an older save when that is not zero. What each older save lacks follows
from the table. When the saved layout changes without an entry, a test fails
and prints the entry to add at the end. Leave the older entries as they are:
they describe files that players already have.

Keep the published writers' inputs in the
[release fixtures](../../tools/save_compatibility/fixtures/README.md). Add a
frozen file from the new writer whenever the envelope or layout changes.
For the layout this build writes, one command in that README converts the
newest frozen save into it, names the file for the layout and records its
checksum; the tests find it by its layout, so it needs nothing else. For a
released writer's file, record the release or pre-release revision, build
configuration and reproduction command. Register that file and its wire
identity in [the matrix](../../src/sim/snapshot/release_save_tests.rs). Keep
the older rows and verify each against the new build. Give each release its
own row even when its writer shares a layout with a previous release.

For a change to a field's meaning, add a save containing that state and check
what it does after load. For a change inside an optional or repeated value,
keep both an empty case and a populated case from the historical writer.
Examples in the matrix are a queued speed change
that takes effect on the next frame and a unit that must leave a map tunnel
with its cell membership restored. The v0.4.0 glow case keeps one live and
one expired AlphaShape. Conversion sets their animation-listener flags to
false, preserves their positions and ownership, and allows the next tick to
remove only the expired glow. The ordinary v0.4.0 save covers the empty
collection. The pre-release writer at `eb05f451e` uses layout
`0xFD54FFFF`. Its saved object images predate the alternate-theater ART
flag and convert with that flag off. The `41f140f93` writer's layout
`0xCB545137` predates the fixed high-bridge deck level and Fly's EMP spin;
its bridge cells convert with no fixed deck. The `6d6caa108` writer's layout
`0xCADF6067` predates a map House's Ares `Degrades=`; its Houses convert with
none and keep their country's answer. The `ffe8b25af` writer's layout
`0xD6C75D57` predates the Firestorm ice chain; its worlds convert with no ice.
The `93ab2ce86` writer's layout `0xAFC7F643` predates the pending terrain
dent; it converts with none pending. The `06789b62b` writer's layout
`0x82C32EA4` predates the Tiberian Sun limpets; its objects convert with none.
The `8d55b4a73` writer's layout `0xF6127DC1` predates Tiberian Sun's
BounceSound and ExpireSound; its animation types convert with neither sound.
The `8852f7a76` writer's layout `0x9441E8D8` predates the Kratos infantry firing
offsets. Its saves convert with Kratos off, as those matches played. The
`bc55c35e7` writer's layout `0x9F1BD701` predates Tiberian Sun webs and
the processed rules' NPatch key reads; its saves convert with no web and the
switch off, as those matches played. The `30e9a0f38` writer's layout
`0xF215BF3A` predates the Wasm extension modules, Phobos ArtImageSwap and the
NPatch reads; its saves convert with no module, no swapped image and the
switch off. Later writers each stored part of the current layout: the
`a33fcac81` writer's layout `0xE18EA373` holds the modules, main's writer from
#5205, layout `0x8C73B1B3`, the swap, the `2e39b88dd` writer's layout
`0xB65C0664` the modules and the swap, the `2e67ebaa8` writer's layout
`0xE5279FB2` only the NPatch reads, the `fb29ff473` writer's layout
`0xBA51A42C` all three without the modules' control points, the NPatch branch's
`0xA4F12FAC` its launch setting, and the `d17e45e42` writer's layout
`0x919AB3CD` the modules with their control points.
Each converts with its missing parts empty: no projectile path, push or
immunity modifier, no swapped image, and without the reads the switch stays
off, or without the setting it reads Auto, as those matches played. No frozen
save holds `0x8C73B1B3`. The `b268ba798` writer's layout `0xC66CE753` holds
everything but the client
modules' state of layout `0x9909B4E7` (RFC 0001 section 10: the
messages waiting for `on_message` and the room's `AutomationAllowed`); its
saves convert with no message waiting and automation not allowed. The
`0b918d053` writer predates the module visuals. Later writers retained module
animations (`0xED16B100`), doors (`0x9593BB1E`) and image overrides
(`0xAA201352`). Conversion keeps each saved collection and starts the
missing ones empty. The `c3609b58a` writer covers layout `0xD5A96CCA`,
which holds the former external AI controller flag and economy settings.
On load, those computer houses resume ordinary AI with their saved money,
units and production queues. Any saved Wasm control claims still apply.
The next save clears the retired settings.

The `0xC0BB86C8` writer saves each object's warp-out flag. A Chronosphere can
clear it while a Chrono Legionnaire is still erasing the object. Earlier
layouts, including `0xD5A96CCA`, recover the state those games used from the
stored erase head, Teleport departure flag and Ares building chronoshift flag.
Its saves convert with no NPatch launch setting, which reads as Auto. The
merged writer's layout `0xC3475E7D`, which v0.4.3 released, stores that
setting beside the warp-out flag; a later save preserves which effect last
wrote the flag.

The `91a672bbb` writer's layout `0x990DEC1E` adds what Wasm modules set on a
house's production (RFC 0001 0.3.0): each house's `IgnorePrerequisites` and
`InstantProduction`, the rules a module changed during the match, and the
types a `ProductionAllowed` answer let past the gates. v0.4.3 and older saves
convert with all three empty, since no module had set them. It also stores the
cell each unit's `SensorsSight=` circle sits at. Converted units have none, so
the game looks for each circle at the unit's last Unlimbo or PerCell cell.

The `3d1927ff9` writer's layout `0xD9EF86C1` adds VERA's
[No Harvester Auto-Attack](no-harvester-auto-attack.md) match option
(`GameOptions::no_harvester_auto_attack`). Every older save converts with it
off, as those matches played.

The sparse building-facts writer's layout `0xE0334F41` nests the six
structure-only building facts at the same positional bytes, so every older
writer's saves convert with no field edits and the six facts keep their order.

The `384dc4046` writer's layout `0xB3B99F82` nests the world's MapClass
fields, the zone grid through the smudges, in one `WorldMap` at the same
positional bytes, so every older writer's saves convert with no field edits.

The `272bc4f52` writer's layout `0xD7451610` adds the extra concurrent
Lightning Storms (`LightningStorm::more`,
[concurrent storms](lightning-storm-concurrency.md)). Every older save converts
with none, as those games played one storm.

The `96902ab33` writer's layout `0xE1C54EBA` adds the AI each House plays
(`HouseState::ai_profile`, [VERA AI](vera-ai.md)). Every older save converts
with every House on Original AI, as those games played.

The Battle Bunker air-target writer used layout `0xC85F82C5`. Its saved
weapon selections carry over. Layout `0xCB17F74B` stores the Brutal VERA commander's memory and orders.
Earlier saves resume their existing team AI. New Brutal VERA games resume
scouting and production from the saved plan.

The `a37147b3f` writer's layout `0xC6F91C13` adds each processed rules
layer's [`PhobosInputs`](../../src/rules/phobos_switch.rs) — the `[General]`
keys the passes read — and the launch setting. Older saves kept neither, and
they also predate the new `[General] Ares`, `[General] Kratos` and
`[General] Phobos` master switches: conversion restores the empty read list and
the setting Auto, and keeps those older games on the answer their own keys
decided instead of letting a master key in their saved INI turn an extension
on. A saved world keeps the answer those decided (`RuleSet::phobos`), so a game
resumed under a different `[VERA] Phobos=` keeps playing the one it saved.

Layout `0xCBE3C4AD` records which controller ordered a factory product. A
Brutal VERA commander can deliver its own order after a map script takes
over production. A script can still place its building after it gives
control back. Layout `0x9528E5DF` also stores the NPatch side rules from
layout `0xE1B26E8B`. Both earlier layouts can resume their original factory
orders and progress.

Layout `0xE4D8B70C` combines the random-map derelict marker from `0xDF560DF7`
with the manager tables from `0xA98C3390`. Both layouts can be converted. Earlier saves keep their original online or offline setting when
converted. Regenerating a map from its seed records its derelicts for capture.

The `7f10b24a6` writer's layout `0xB7E15F39` adds each BuildingType's base
defense values, which RA2 Mode derives from its weapons after every Rules
pass (`ProcessedType::ra2_base_defense`, [RA2 Mode](ra2-mode.md)). Layout
`0xAF527369` combines `ProcessedType::ra2_base_defense` with the derelict
power latch and envelope manager tables from `0xE4D8B70C`. Every older save
converts with zeros for the base defense values, the values those games read. A
build before this writer cannot load its saves.

Layout `0x84A0D500` stores the Phobos AutoDeath and PassengerDeletion state:
each object's shield and placement history, its AutoDeath and
PassengerDeletion timers, its pending-death and revert-on-exit flags, each
House's separate limbo counters, the DigitalDisplay shape history, each anim's
invoker and invoker House, and the scenario's registered AutoDeath object ids.
A `0x914E4CE9` save converts with each of those empty or off, as those games
played; its existing objects, Houses and projectile fallback Houses keep their
saved state.

Layout `0xE22F31C7` stores the Phobos house force and team Move tuning: each
House's `OnlyTargetHouseEnemy` override (disabled, forced off or on, or its
stored random draw) and each team script's `CloseEnough` distance and
`MoveMissionEndStatus` (0 leader, 1 any member, 2 all members). A `0x84A0D500`
save converts with the override disabled and the distance unset, so those games
keep deciding the house force from the team-level `OnlyTargetHouseEnemy=` and
the distance from `[General] CloseEnough=`, and keep the leader-only arrival
check. Its existing objects, Houses and team scripts keep their saved state.

Layout `0xECEBF24E` stores VERA's Upgrade Crate Limit: the match option and
how often each object took each upgrade crate under it. A `0xE22F31C7` save
converts with the option off, gamemd's own, and no counts, as those games
played.

Layout `0xCC5E136F` stores VERA's Extra Upgrade Crates: the match option and
how often each object took the Range, Rate of Fire, HP and Healing crates. A
`0xECEBF24E` save converts with the option off and no counts, as those games
played.

Layout `0xB868EF26` combines the Phobos AttachEffect list with the Extra
Upgrade Crates writer. Layout `0xE0D664DC` adds the Phobos superweapon
sidebar's collapsed flag (`SavedSidebarOrder::sw_sidebar_expanded`). A
`0xB868EF26` save, or any older layout that stored a sidebar order, converts
with the column expanded; the converter inserts the missing flag instead of
guessing a collapsed state. A save without a retained sidebar order keeps
starting a new scenario's column expanded.

Layout `0xF7DB4561` combines the Phobos PipScale house weed store and the
custom insignia with each jumpjet's `CrashROT=`: the saved
`JumpjetFlightParams.crash_rot` replaces the stock `0x2D00` per-frame crash
spin when it is non-negative. The custom-insignia writer `0xF14A5A5B`, the
PipScale writer `0xB79B9874`, the ore-spawner writer `0xCD11912E` and every
older save lack it; conversion reads `-1`, so those jumpjets keep the stock
spin. New saves preserve the weed store, the insignia and the crash rotation
across load.

Layout `0x85527908` stores [OverlayTypes](map-format.md) ids above 254: each
`OverlayCell` keeps the byte every older writer stored as the id's low byte and
adds `overlay_id_high` beside it. A stored byte is 0..=254 and never needs a
high byte, so the factory-restrictions writer `0x954F3458` and every older
layout convert with a zero high byte and their walls, ore and crates keep the
id they were saved with.

Layout `0xA335AD26` adds `ActionHeld::routines` to store engine-side Wasm micro
routines attached by `AttachRoutine` (1043, RFC 0001 version 0.6.5). Every
earlier layout converts with an empty routine map.

Layout `0xF88A2CE0` adds the writing build's version (`build_version`) to the
snapshot and its header. Layout `0x97E304EA` merges that change with the
Kratos AttachEffect layout, layout `0x9B2E75EB` merges it with main's
cloak-field layout `0xC0F5D3D6`, and layout `0xD86A0673` merges it with VERA's
Computer Takeover layout `0xE94AE689`; these merge layouts add no saved
fields. Earlier saves migrate with an empty version field; the converter then
records this build's version in the converted snapshot, while an untouched
older file in the list falls back to its layout's release.

[Fix Original Gameplay Bugs](original-bug-fixes.md) now decides three
corrections VERA used to play in every game: a War Factory captured while it
lets a vehicle out (#3593), a `Crashable=` transport destroyed on the ground
(#2958) and a two-barrelled vehicle's single shots (#2949). The save layout
and the stock rules digest are unchanged, so older saves and replays load as
before but play these three as the original game unless their rules turn the
box on. A replay that relied on the old behavior goes out of sync from the
frame where one of them first matters; such replays are not converted. Rules
that set `[General] AlternateSingleBurstUnitSides=yes` keep their digest and
play that key as before, and `=no` already had its own.

Run the menu and compatibility tests with this command.

```sh
python -m tools.cargo_run -- test --locked -p vera20k-sim-snapshot --no-default-features --features test-support --lib sim::snapshot::release_save_tests::
python -m tools.cargo_run -- test --locked -p vera20k --no-default-features --lib app::persistence::save_write_tests::
python -m tools.cargo_run -- test --locked -p vera20k-ui -p vera20k-i18n --lib -- ui::shell::saved_file_input:: i18n::tests::shipped_languages_are_complete
```

The tests use redistributable authored data. They exercise the desktop
repository and backup, the normal GPU-independent preparation of resources
and the saved world, the running simulation, the current writer and a
second cold restore. Presentation upload and rendering can be exercised
separately in the game.

To check the shipping layout as well as the one compiled into the test
executable, build the stock `snapshot-layout` binary without test features
and set `VERA20K_STOCK_WRITER_LAYOUT` to its output; the test then compares
it with the newest frozen save.
