# Guard zone

A VERA feature inspired by *Command & Conquer: Generals* and *Zero Hour*; the
original Red Alert 2 / Yuri's Revenge has no continuous air-patrol guard order.

Select one or more armed ground units or aircraft, press the **Guard Zone** key
(**Alt+G** by default), and left click the area to guard. A second press of the
key, or a right click, disarms the click again.

While armed, a circle under the cursor shows the guarded area (green for ground
or mixed forces, sky blue for aircraft, red where the click is outside the
playfield). While guarding units are selected, their guard circles remain
visible on the ground.

## Ground units

- Infantry and vehicles move to the guarded area (using attack-move when their
  type supports it) and hold position inside it.
- Any visible, hostile unit or structure entering the guard radius (8 cells) is
  engaged automatically, respecting shroud, fog of war, cloak, disguise, and
  weapon targeting rules.
- When all enemies in the zone are destroyed or retreat beyond the leash
  (11 cells from the center), the units return to the guarded area.

## Air units

- Aircraft with ammo (or unlimited ammo) take off and fly a continuous patrol
  orbit over the guarded area at cruise altitude, never landing prematurely.
- Any visible enemy entering the guard radius that the aircraft can engage is
  attacked automatically.
- When a finite-ammo aircraft runs out of ammo, it automatically returns to a
  friendly airfield (`UnitReload=yes`) to reload.
- Once fully rearmed, it automatically takes off again, flies back to the
  guarded area, and resumes patrolling.

## What ends a guard assignment

- Starting another match.
- Pressing **Stop** or giving the unit any new manual order (Move, Attack,
  Deploy, Scatter, Guard, Formation Line, or Ferry).
- Giving the unit a new Guard Zone order, which replaces its previous zone.
- The unit is destroyed, changes owner, or boards a transport.

## Compatibility

- Guard Zone is local player input policy: it emits only ordinary synchronized
  orders (`Move`, `Attack`, `AttackMove`, `Guard`, `Enter`).
- Nothing new goes over the network; other players' games need no knowledge of
  it, and replays record the issued orders automatically.
- Assignments are local to the match, not saved in save games, and not used by
  computer houses.

## Keys

The key is **Guard Zone** (`GuardZone`) in the VERA category of Keyboard
Options (default **Alt+G**) and can be rebound or unbound there.

## Code

`src/app/input/guard_zone.rs` and
`src/app/presentation/render/guard_zone_lines.rs`.
