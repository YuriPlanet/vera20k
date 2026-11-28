# Guard zone

A VERA feature inspired by *Command & Conquer: Generals* and *Zero Hour*; the
original Red Alert 2 / Yuri's Revenge has no continuous air-patrol guard order.

Select one or more armed ground units, aircraft, or production buildings, press
the **Guard Zone** key (**Ctrl+G** by default), and left click the area to
guard. A second press of the key, changing selection, or a right click disarms
the click again.

While armed, a circle under the cursor shows the guarded area (green for ground
or mixed forces, sky blue for aircraft and airfields, red where the click is
outside the playfield). While guarding units or guarded production buildings are
selected, their guard circles remain visible on the ground.

## Ground units

- Infantry and vehicles advance toward the guarded area with attack-move (when
  supported), automatically engaging enemies encountered along the way.
- Long-range / siege units (weapon range >= 6 cells) stop at a standoff hold
  radius near the outer perimeter instead of diving into the center, prefer
  targets already within weapon range, and tighten their pursuit leash to the
  guard perimeter.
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
  their payload in orbit when all present targets are already saturated.
- When a finite-ammo aircraft runs out of ammo, it automatically returns to a
  friendly airfield (`UnitReload=yes`) to reload.
- Once fully rearmed, it automatically takes off again, flies back to the
  guarded area, and resumes patrolling.

## Production buildings

- Barracks, War Factories, Naval Yards, and Airfields can also be assigned a
  Guard Zone.
- Every newly produced armed unit exiting a guarded production building is
  automatically enrolled into that building's guard zone (for example, newly
  built aircraft automatically take off and join the airfield's air patrol).
- Setting a manual rally point (`SetRally`), stopping, selling, or losing the
  building cancels its factory guard binding.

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
  orders (`Move`, `Attack`, `AttackMove`, `Guard`, `Enter`).
- Nothing new goes over the network; other players' games need no knowledge of
  it, and replays record the issued orders automatically.
- Assignments are local to the match, not saved in save games, and not used by
  computer houses.

## Keys

The key is **Guard Zone** (`GuardZone`) in the VERA category of Keyboard
Options (default **Ctrl+G**) and can be rebound or unbound there.

## Code

`src/app/input/guard_zone.rs` and `src/app/presentation/render/guard_zone_lines.rs`.
