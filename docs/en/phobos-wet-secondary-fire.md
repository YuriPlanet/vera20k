# Optional Phobos land-only secondary-fire sequences

Yuri's Revenge plays a swimming infantryman's `SecondaryFire` and
`SecondaryProne` sequences on water. `InfantryClass::Do_Action`'s water remap
(`0x0051D7DE..0x0051D83D`) leaves action records 40 and 41 out of its table, so
the man plays the land sequence above water. Phobos'
`InfantryClass_DoAction_Water` hook (`0x51D7E0`, five bytes) sends both records
to `WetAttack` (record 22, `0x51D82F`) instead, and offers a key to keep the
original behaviour.

```ini
[General]
SecondaryFireSequenceLandOnly=true ; boolean, default true

[SOMEINFANTRY]                      ; the Image section in art.ini
SecondaryFireSequenceLandOnly=      ; boolean, defaults to [General]
```

The hook runs only in `Do_Action`'s water branch: a type whose `MovementZone` is
`AmphibiousDestroyer`, standing on a Water or Beach cell (`2` or `6`, and not on
a bridge). The branch's other rows keep their targets: `Ready` and `Prone` go to
`Tread` (16), `Walk` and `Crawl` to `Swim` (17), `Attack` and `FireProne` to
`WetAttack` (22), and `Idle1..4` to 18..21. `SecondaryFireSequenceLandOnly`
adds records 40 and 41 to the `WetAttack` target; `false` leaves them to the
water branch's `other` arm, which is Yuri's Revenge's own behaviour. The shot
itself is unchanged — the weapon, its rate and the discharge frame still come
from the weapon and the type's art — but the sequence that carries it is now
`WetAttack`, whose frames and delays gate the shot.

The infantry image key is nullable. An absent key defers to `[General]`, a
present one wins, and a later rules pass whose Image section lacks it keeps what
an earlier pass read, as `InfantryTypeClass::ReadINI` (`0x005246A1..0x0052472D`)
reads that section on every reached pass. Only `[InfantryTypes]` sections are
read for it, so a key on a vehicle or building Image section changes nothing.

The feature turns on with its keys like every Phobos input
([the Phobos switch](phobos.md#the-phobos-switch)); `[General] Phobos=no` still
wins, and with neither key set and no `[General] Phobos=` a game plays the
original's land sequences above water.

## Where VERA20K owns it

- `rules/object_type.rs` — `InfantryArt` reads `SecondaryFireSequenceLandOnly`
  from the Image section on every reached pass; `project_infantry_art` copies it
  to the type (`ObjectType::secondary_fire_sequence_land_only`).
- `rules/ruleset/general.rs` — `[General] SecondaryFireSequenceLandOnly`,
  default true.
- `rules/ruleset/country_side.rs` — `secondary_fire_sequence_land_only_for`
  resolves the image value, then `[General]`, under the Phobos switch, for
  infantry types only.
- `sim/movement/infantry_action.rs` — `remap_water_action` holds the water
  table, including the Phobos pair; `infantry_do_action` calls it for a
  water-borne `AmphibiousDestroyer`.
- `rules/ruleset/config_hash.rs` — the key enters the multiplayer rules digest
  when it changes the resolution, because it changes which sequence gates the
  shot.

`[General] OnlyUseLandSequences` is the same hook's early-out: when enabled,
`Do_Action` keeps every requested record on water as well, so `Walk`, `Crawl`,
`Attack` and `FireProne` keep their land sequences instead of taking the water
remap. VERA20K implements it in `remap_water_action` and the type-level ART
key is documented in
[the infantry/vehicle extension page](phobos-infantry-vehicle-extensions.md).
