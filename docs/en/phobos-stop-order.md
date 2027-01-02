---
layout: default
title: "Phobos Stop order"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos Stop order

With [Phobos on](phobos.md#the-phobos-switch) the Stop key follows Phobos's
rework. It has no key of its own, and with Phobos off Stop is the original's.

- **Attack-move.** Stop ends it. In the original a unit stopped in a fight goes
  on to the destination of its attack-move afterwards.
- **Guarded area.** A unit told to guard an area gives the post up and guards
  where it stops, instead of driving back to it. A type with
  `DefaultToGuardArea=yes`, such as a dog, a Brute, a Terror Drone, a Chaos
  Drone or a Giant Squid, keeps guarding an area, now around the place where it
  stops.
- **Deploy weapon.** A vehicle that fires its deploy weapon over and over, such
  as a deployed Chaos Drone, ends that and goes on Guard. The original only
  clears its target, and it fires again.
- **Waiting to enter.** A unit waiting for its turn at a building no longer
  enters it after Stop.
- **Low ground behind a cliff.** The original ignores Stop for a unit whose
  flat cell is drawn behind higher ground. Now it lets go of its target; a move
  still runs to its end. A flyer over such ground halts as anywhere else.
- **Jumpjets.** One more than a cell away from its destination halts in the
  next cell ahead instead of turning back to the cell below it. A closer one
  settles at its destination.
- **Aircraft.** An empty aircraft on its way to its pad keeps the pad and
  flies on. An `AirportBound=yes` aircraft with ammo drops its target and flies home at
  once instead of waiting in the air. Another aircraft with ammo halts in the
  next cell ahead, as a Jumpjet does. An aircraft that guards an area with
  [`ExtendedAircraftMissions=yes`](phobos-extended-aircraft-missions.md) gives
  it up, instead of flying back to it.

An aircraft standing on its pad keeps it through Stop under
[Fix Original Gameplay Bugs](original-bug-fixes.md) too.

Source (Phobos develop `cd63bf031f`): `EventClass_RespondToEvent_Stop`, hook
`0x4C75DA`, and the patch `0x4C752A` to `0x4C757D`
(`src/Misc/Hooks.BugFixes.cpp`), in place of `0x004C75DA..0x004C7629` of the
original; `EventClass_Execute_StopCommand`, hook `0x4C7512`
(`src/Ext/Techno/Hooks.Misc.cpp`). Phobos 0.4.0.2 left an aircraft its guarded
place on Stop.

## Where VERA20K owns it

- `rules/ruleset/lookup.rs` — `phobos_stop`.
- `sim/world/world_commands/stop.rs` — the deploy weapon, the target, the post
  and the destination; `world_commands.rs` keeps the parts both share.
