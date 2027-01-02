---
layout: default
title: "Custom water wakes"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Custom water wakes

This Phobos feature is in every build and switches on with the Phobos switch.
It chooses the animation a moving unit leaves on water, and gives a unit type
its own animation for the movement wake, a parasite grapple, and sinking.

```ini
[General]                         ; rulesmd.ini
Wake.Grapple=                     ; AnimationType, defaults to the type's Wake
Wake.Sinking=                     ; AnimationType, defaults to the type's Wake

[AudioVisual]                     ; rulesmd.ini
WalkLocomotorMakesWake=false      ; boolean, default no
HoverLocomotorMakesWake=true      ; boolean, default yes
DriveLocomotorMakesWake=true      ; boolean, default yes
ShipLocomotorMakesWake=true       ; boolean, default yes

[TechnoType]                      ; a [VehicleTypes] or [InfantryTypes]
                                  ; entry for movement; any TechnoType as a
                                  ; parasite victim
MakesWake=                        ; boolean, defaults to the switch for the
                                  ; active locomotor
Wake=                             ; AnimationType, defaults to [General] Wake
Wake.Grapple=                     ; AnimationType, defaults to [General]
                                  ; Wake.Grapple, then this type's Wake
Wake.Sinking=                     ; AnimationType, defaults to [General]
                                  ; Wake.Sinking, then this type's Wake
```

`MakesWake` is a Phobos `Nullable<bool>`: an absent, empty or invalid value
follows the `[AudioVisual]` switch for the locomotor the unit is using now,
`yes` leaves a wake with any of the four supported locomotors, and `no`
suppresses it even where the global switch is on. The three animation keys are
`Nullable` animation names: `<default>`, `none` and `<none>` clear that layer
and fall through to the next one; an empty value keeps the earlier layer.

Movement wakes are produced for Unit and Infantry objects only. An Aircraft does
not leave a movement wake, but its `Wake.Grapple` is read when it is the victim
of a parasite grapple. `Wake.Sinking` applies to Unit hulls; an Aircraft sink
keeps `[General] Wake`.

The fallback chains are:

- movement: `[TechnoType] Wake` → `[General] Wake`;
- grapple: `[TechnoType] Wake.Grapple` → `[General] Wake.Grapple` →
  `[TechnoType] Wake` → `[General] Wake`;
- sinking: `[TechnoType] Wake.Sinking` → `[General] Wake.Sinking` →
  `[TechnoType] Wake` → `[General] Wake`.

Reading any of these keys is a Phobos input and turns Phobos on for that game.
`[General] Phobos=no` keeps all of them off even when the sections carry the
keys, and the launch setting is the outer answer. A save, a replay and every
player in an online match carry the same parsed values with the rules.

## Stock behaviour

With Phobos off, `Drive`, `Hover` and `Ship` still leave `[General] Wake`;
`Walk` leaves none. A `Ship` with `Underwater=yes` leaves none, as do all
locomotors on a bridge, any unit not currently moving, and a `Hover` inside a
tube. A parasite grapple and a sinking hull use `[General] Wake`. The new
global `Wake.Grapple` and `Wake.Sinking` keys are ignored.

With Phobos on, the four `[AudioVisual]` switches are read with the defaults
shown above, so stock data keeps the same Drive/Hover/Ship wakes and adds no
Walk wake. The type keys only override what the active locomotor would
otherwise do.

In Yuri’s Revenge 1.001, a Giant Squid can grapple a target on water even
when that target lacks `Naval=yes`. The grapple uses the stock `SQDG`
artwork and the squid’s house colours. The directional `SQDG_N` and related
firing animations end when the squid leaves the map to grab the target.
`Wake.Grapple` changes the ripples around the victim.

## Native sites

- Drive: `0x4B079D` reads `MakesWake`, `0x4B0828` is its no-wake arm, and
  `0x4B0814` reads the wake animation.
- Hover: `0x514A32`, no-wake `0x514AC8`, animation `0x514AB4`.
- Ship: `0x69FE4A`, no-wake `0x69FEF0`, animation `0x69FEDC`.
- Walk: `WalkLocomotionClass_Process_Wake` at `0x75AC93`; it checks
  `Is_Really_Moving_Now` (`0x0075CB20`), `CurrentFrame % 10 == 0`, the bridge
  flag and a Water land type before constructing the wake.
- Parasite: the victim pointer is saved at `0x629E9B`, the animation is chosen
  at `0x629FA3`, and the hook resumes at `0x629FA9`.
- Sinking: `0x7365AD` (Unit AI) and `0x737F05` (ReceiveDamage), resuming at
  `0x7365B3` and `0x737F0B`.

Source: `src/Ext/Techno/Hooks.Misc.cpp`, `src/Ext/TechnoType/Body.cpp` and
`src/Ext/Rules/Body.cpp` (by Noble Fish).

## Where VERA20K owns it

- `rules/ruleset/general.rs`: `[General] Wake.Grapple` and `Wake.Sinking`, and
  the four `[AudioVisual]` switches, read through
  `phobos_switch::phobos_read`.
- `rules/object_type.rs` and `rules/object_type/reader.rs`: a TechnoType's
  `MakesWake`, `Wake`, `Wake.Grapple` and `Wake.Sinking` as nullable overrides.
- `rules/object_type/queries.rs`: `makes_wake` chooses the active locomotor's
  answer, and `wake_name`, `grapple_wake_name` and `sinking_wake_name` walk the
  fallback chains.
- `sim/world/mod.rs`: `wake_anchor_for` keeps the native cadence and water
  gates, then returns the type's animation name; Walk uses
  `is_really_moving_now`, the other three use `is_moving_now`.
- `sim/world/sim_frame_upkeep.rs`: `spawn_wakes_for_frame` resolves each hull's
  type and interns its own animation name.
- `sim/combat/parasite_grapple.rs`: `grapple_wakes` uses the victim's
  `Wake.Grapple` chain.
- `sim/world/sinking.rs`: `tick_ship_sinking` uses the sinking hull's
  `Wake.Sinking` chain.
- `rules/effect_asset_catalog.rs`: binds the global and per-type wake names to
  ART even when no other producer names them.
- `rules/ruleset/config_hash.rs`: the global switches and authored type values
  enter the multiplayer rules digest while Phobos plays.

## Compatibility notes

- Only Drive, Hover, Ship and Walk have a Phobos wake hook. A type using Mech,
  Fly, Jumpjet, Rocket, Teleport or Tunnel locomotor leaves no movement wake
  even with `MakesWake=yes`; `makes_wake` answers false for those kinds.
- The walk cadence is the binary frame's `% 10 == 0`, matching the frame gate
  the native Walk hook reads. Drive and Hover use `% 10`, Ship uses `% 8`.
- Other stock users of `[General] Wake` (a chunk landing in water, a meteor
  impact and similar effects) keep that animation. `Wake.Grapple` and
  `Wake.Sinking` affect only the parasite-victim and ship-sinking paths Phobos
  hooks.
- `Wake.Sinking` applies to Unit hulls. An Aircraft sink keeps `[General] Wake`:
  the native hooks for this feature are the UnitClass sites `0x7365AD` and
  `0x737F05`, while the Aircraft sink suffix at `0x414DB6` is outside them.
- A `Hover` unit that enters a tube stops producing wakes before the tube
  check; the rest of the tube turn already suppresses the animation.
