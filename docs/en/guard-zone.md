---
layout: default
title: "Guard zone"
lang: en
---

# Guard zone

A VERA feature inspired by *Command & Conquer: Generals* and *Zero Hour*; the
original Red Alert 2 / Yuri's Revenge has no continuous air-patrol guard order.

- **Combat units & production buildings**: select armed ground units, aircraft,
  or production buildings (Barracks, War Factory, Naval Yard, Airfield), press
  the **Guard Zone** key (**Ctrl+G** by default), and left click the area to
  guard.
- **Support / superweapon buildings**: select one or more support buildings
  (with no mobile units selected), press the **Guard** key (**G** by default —
  retail buildings do not use `G`), and left click the support deployment area.
  This keeps dual-role buildings such as the American Air Force HQ unambiguous:
  `Ctrl+G` sets its aircraft patrol rally zone (blue ring), while `G` sets its
  paratrooper drop zone (amber gold ring).
- A second press of the arming key, changing selection, or a right click disarms
  the click again.

While armed, a circle under the cursor shows the guarded area (green for ground
or mixed forces, sky blue for aircraft and airfields, amber gold for support
buildings, red where the click is outside the playfield). While guarding units
or guarded buildings are selected, their guard circles remain visible on the
ground.

## Ground units

- Infantry and vehicles advance toward the guarded area with attack-move (when
  supported), automatically engaging enemies encountered along the way.
- Ranged / siege units (weapon range >= 6 cells) stop at a standoff hold radius
  near the outer perimeter instead of diving into the center, prefer targets
  already within weapon range, and tighten their pursuit leash to the guard
  perimeter.
- Units stay committed to a valid target for at least 3 seconds (`45` ticks) so
  units that need to orient or turn (such as Siege Choppers and tanks) never
  oscillate or spin in place.
- Any visible, hostile unit or structure entering the guard radius (8 cells) is
  engaged automatically with threat prioritization (armed combatants and base
  defenses first) and overkill fire distribution, respecting shroud, fog of war,
  cloak, disguise, and weapon targeting rules.
- Temporary uncontrollability (such as multi-missile spawners mid-launch, EMP,
  or chrono warp) pauses orders without cancelling the guard assignment.

## Air units

- Aircraft with ammo (or unlimited ammo) take off and fly a continuous patrol
  orbit over the guarded area at cruise altitude, never landing prematurely.
- Targets are prioritized by threat (anti-air defenses and AA units first, then
  armed combat threats weighted by warhead effectiveness) and fire is
  distributed across targets to avoid overkill. Extra finite-ammo aircraft hold
  their payload in orbit when all present targets are already heavily saturated.
- When a finite-ammo aircraft runs out of ammo, it automatically returns to a
  friendly airfield (`UnitReload=yes`) to reload.
- Once fully rearmed, it automatically takes off again, flies back to the
  guarded area, and resumes patrolling.

## Production & support buildings

- **Production buildings (`Ctrl+G`)** (Barracks, War Factories, Naval Yards,
  Airfields) automatically enroll every newly produced armed unit exiting that
  building into its guard zone.
- **Support / superweapon buildings (`G`)** (such as Tech Airports, American Air
  Force HQ, Nuclear Missile Silos, Weather Control Devices, Psychic Dominators,
  and Genetic Mutators) automatically activate their ready support power onto
  the deployment zone:
  - **Shared house-unique powers** (`SuperWeaponPerBuilding=no`, such as
    multiple captured Tech Airports sharing one `ParaDropSpecial`): only one
    global deployment zone is kept per power, and the most recently assigned
    zone replaces the previous one.
  - **Per-building powers** (`SuperWeaponPerBuilding=yes`, VERA20k's Superweapon
    Limit): each building keeps its own independent deployment zone and fires
    when its own shot (`SuperWeaponInstance::charge_owner()`) is ready.
  - **Reinforcements** (`ParaDrop`, `AmerParaDrop`, `UnitDelivery`, `DropPod`)
    launch onto the guard center when ready and automatically enroll the landed
    units into the guard zone.
  - **Offensive strikes** (`MultiMissile`, `LightningStorm`, `PsychicDominator`,
    `GeneticConverter`, `IonCannon`, `EMPulse`, `GenericWarhead`,
    `HunterSeeker`) fire at the densest visible enemy cluster inside the guard
    zone, holding fire when the zone is empty. The powers that can cause
    significant friendly fire (`MultiMissile`, `LightningStorm`,
    `PsychicDominator`, `GeneticConverter`, `IonCannon`, `GenericWarhead`)
    also skip aim cells with friendly or allied forces within the blast safety
    radius (4 cells); `EMPulse` and `HunterSeeker` aim without that check.
  - **Recon powers** (`SpyPlane`, `PsychicReveal`, `SonarPulse`) launch at the
    guard center when ready.
- Setting a manual rally point (`SetRally`) clears only a production building's
  factory binding (leaving an independent support deployment zone intact on
  dual-role buildings); stopping, selling, or losing the building cancels its
  bindings.

## What ends a guard assignment

- Starting another match.
- Pressing **Stop** or giving the unit any new manual order (Move, Attack,
  Deploy, Scatter, Guard, Formation Line, or Ferry), or setting a manual rally
  point on a guarded factory.
- Giving the unit or factory a new Guard Zone order, which replaces its previous
  zone.
- The unit or building is destroyed, changes owner, or boards a transport.

## Compatibility

- Guard Zone is local player input policy: it emits only ordinary synchronized
  orders (`Move`, `Attack`, `AttackMove`, `Guard`, `Enter`, `LaunchSuperWeapon`).
- Nothing new goes over the network; other players' games need no knowledge of
  it, and replays record the issued orders automatically.
- Assignments are local to the match, not saved in save games, and not used by
  computer houses.

## Keys

The key is **Guard Zone** (`GuardZone`) in the VERA category of Keyboard
Options (default **Ctrl+G**) and can be rebound or unbound there. Support
buildings reuse the standard **Guard** key (**G** by default).

## Code

`src/app/input/guard_zone.rs` (with `guard_zone/targeting.rs` and
`guard_zone/buildings.rs`) and `src/app/presentation/render/guard_zone_lines.rs`.
