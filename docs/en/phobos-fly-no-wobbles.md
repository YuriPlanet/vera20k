# Optional Phobos FlyNoWobbles

This port decides whether technos on `Locomotor=Fly` wobble, instead of the
retail rule that reads `IsDropship` alone. It is in every build and switches on
from the keys below; `[General] Phobos=` and the player's setting stay the
master switches, so a game without the keys keeps the retail read.

```ini
[AudioVisual]
FlyNoWobbles=          ; boolean, unset keeps the retail rule

[SOMETECHNO]           ; TechnoType, aircraft only
FlyNoWobbles=          ; boolean, defaults to [AudioVisual] FlyNoWobbles
```

In vanilla the wobble is gated on `TechnoType+C95` (`IsDropship`) at `0x4CF8B1`
(`mov cl, byte ptr [eax+0xC95]`, six bytes), inside
`FlyLocomotionClass::Draw_Point`, so a mod could only stop the wobble by also
taking every other `IsDropship` behaviour; `0x4CF8B7` tests that byte and
`0x4CF8B9` jumps to the exit at `0x4CF914`. The TechnoType key wins, then the
global key, then that retail rule: leaving both unset still means "wobble unless
the type is a dropship", and setting both is how a dropship gets the wobble
back.

Source: `FlyLocomotionClass_Draw_Point_NoWobbles` at `0x4CF8B1`
(`src/Ext/Techno/Hooks.cpp`, hook length 6, resume `0x4CF8B7`), the
`AircraftTypeExt` field in `src/Ext/AircraftType/Body.cpp`, and the `RulesExt`
read from `[AudioVisual]` in `src/Ext/Rules/Body.cpp`. Phobos holds the key on
aircraft types only, so a repeated key on a ground type is ignored here too.

## Where VERA20K owns it

- `rules/phobos_fly_wobble.rs` — the resolution ladder the hook performs.
- `rules/object_type.rs` — the per-type value, read for `AircraftTypes`.
- `rules/ruleset.rs` — the `[AudioVisual]` value.
- `rules/ruleset/country_side.rs` — `fly_no_wobbles_for`, which keeps the retail
  `IsDropship` read while the Phobos switch is off.
- `render/locomotor_visual.rs` — `fly_draw_point_y`, whose first gate is that
  branch.
- `app/presentation/instances/units.rs` — resolves the value where the aircraft
  body point adds the `Draw_Point` delta.

## Compatibility notes

- The wobble arithmetic stays the retail `Draw_Point` one; only the gate on it
  is configurable.
- The keys only change drawing, so they add no configuration-hash tag of their
  own. An online match still agrees on the whole rules file, so players whose
  values differ are not seated together. Like any Phobos key, one alone turns
  Phobos on for its game.
