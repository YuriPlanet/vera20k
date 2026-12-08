---
layout: default
title: "No Harvester Auto-Attack"
lang: en
---

# No Harvester Auto-Attack

With No Harvester Auto-Attack on, units, defences, Hunter Seekers and hijackers
never choose a harvester as a target by themselves. Unlike Harvester Truce,
harvesters still take damage: a player can order an attack on one, a shot at
something next to it hurts it, and a unit a harvester shoots fires back as it
always does. Harvester Truce stays as the original game plays it, where
harvesters take no damage from explosions at all.

It is off by default. On the skirmish screen, press **Game Options** and tick
**No Harvester Auto-Attack**; `[Skirmish] NoHarvesterAutoAttack=` in VERA.INI
and each saved setup keep it. A LAN or online room plays its host's box, on the
first page of the room's Game Options; rooms don't save it. Campaign missions
and Quick Match play without it, and a launcher's network match (`tools/spawn`)
has no key for it. A save and a replay keep the setting their match started
with.

The option spares the War Miner and Chrono Miner (`Harvester=yes`), Yuri's
Slave Miner until it deploys (`Enslaves=`) and its slaves (`Slaved=yes`), freed
or not. That is more than Harvester Truce spares: the truce's target scan reads
only the `[General] HarvesterUnit=` list (the War Miner and Chrono Miner), and
its Hunter Seeker only `Harvester=yes`.

## How it works

VERA checks the option at three automatic picks, and never sets the scenario's truce bit
(`0x800`):

- the target scan's candidate gate, in the truce's slot in
  `TechnoClass::Evaluate_Candidate` `0x006F8009..0x006F8047`
  (`sim/combat/greatest_threat.rs`), which every automatic pick of a unit, building or
  defence passes;
- the Hunter Seeker's pick, beside the truce's stock gate `0x004CFFB1..0x004CFFD6`, which
  VERA plays as Ares' `TechnoExt::AcquireHunterSeekerTarget` (`sim/hunter_seeker.rs`);
- a hijacker's search for the nearest vehicle to take, Ares'
  `TechnoExt::FindHijackTarget` `0x10046950` (`sim/vehicle_theft.rs`), which a team
  script starts. A player's own order to hijack a harvester still takes it.

The truce's area-damage skip in `DamageArea` `0x00489710..0x00489759` stays off, so
splash hurts harvesters. Return fire needs nothing: `ShouldRetaliate` `0x007087C0` has
no truce check, and a unit that retaliates sets its target without the scan.

`ScenarioSession` owns what the match plays: `no_harvester_auto_attack` reads
`GameOptions::no_harvester_auto_attack` only where the scenario plays its room's options
(`RulePolicy::uses_room_options`), and `no_harvester_auto_attack_spares` says which
objects the three picks leave out. The desync hash adds the option only while it is on.

Online, the host's game sends it as `launch.options.no_harvester_auto_attack`, `true` or
left out ([lobby protocol](lobby-protocol.md)), and on LAN as
`body.room.options.no_harvester_auto_attack`. What an older game or lobby does with it is
in [Networking](Networking.md#room-rules).
