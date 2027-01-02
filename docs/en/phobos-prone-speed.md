# Optional Phobos prone movement speed

Phobos `[General] ProneSpeed.Crawls=` and `ProneSpeed.NoCrawls=` replace the
two hardcoded prone multipliers in `InfantryClass::GetMovementSpeed` with
configurable ones, and `[InfantryTypes] ProneSpeed=` overrides both for a type.
Every build reads the keys; with the Phobos switch off (`[General] Phobos=no`,
the retail default) `RuleSet::prone_speed_for` answers `None` and the original
integer arms run unchanged.

```ini
[General]                     ; rulesmd.ini
Phobos=yes                    ; turns the keys on
ProneSpeed.Crawls=            ; double, default 0.67
ProneSpeed.NoCrawls=          ; double, default 1.5

[INFANTRYTYPE]                ; an [InfantryTypes] entry
ProneSpeed=                   ; double, default: the [General] value Crawls= selects
```

The global keys pick the multiplier by the type's `Crawls=` art flag; the
InfantryType key, when present, overrides both. Any one of the keys is a Phobos
input, so it turns the extension on by itself, while `[General] Phobos=no` keeps
it off whatever the keys say.

## Walking pace

With the Phobos switch on, a walking unit reaches each point of its path by its own speed, without any key. The original puts it there as soon as it is within 16 leptons (15 with the mech locomotor), which skips the end of every cell and saves a frame. Ordinary infantry (`Speed=4`) therefore takes about 4% longer over straight open ground. Units faster than 16 leptons a frame, such as dogs and Terror Drones, keep about their pace (`WalkLocomotionClass_ProcessMoving_SlowdownDistance`, hook `0x0075BD70`; `MechLocomotionClass_ProcessMoving_SlowdownDistance`, hook `0x005B11DD`).

## Native site

`InfantryClass::GetMovementSpeed @ 0x00521D80` reads the prone byte
(`InfantryClass+0x6DB`, `0x00521D8A`) and then branches on the type's `Crawls=`
byte (`Type+0xEBD`, `0x00521D9A`):

| Branch | Retail arithmetic | Native range |
| --- | --- | --- |
| `Crawls=yes` | `speed - speed / 3` | `0x00521DA4..0x00521DBB` |
| `Crawls=no` | `speed + speed / 2` | `0x00521DBC..0x00521DC3` |

Phobos's `InfantryClass_CurrentSpeed_ProneSpeed` hook (`0x00521D94`, six bytes,
`src/Ext/Techno/Hooks.cpp`) replaces the type read with

```cpp
pTypeExt->ProneSpeed.Get(pType->Crawls ? RulesExt::Global()->ProneSpeed_Crawls
                                       : RulesExt::Global()->ProneSpeed_NoCrawls)
```

and returns `static_cast<int>(static_cast<double>(currentSpeed) * multiplier)`
through the shared epilogue at `0x00521DC5`. The product is a plain IEEE double
truncated toward zero. The default 1.5 matches the retail `speed + speed / 2` at
every speed, but 0.67 is **not** `speed - speed / 3`: at ten leptons a crawling
man moves 6 here and 7 there, and at one lepton 0 instead of 1.

## Where VERA20K owns it

- `rules/ruleset/general.rs` — `GeneralRules::prone_speed_crawls` /
  `prone_speed_no_crawls`, defaults 0.67 / 1.5, read with the Phobos double
  reader.
- `rules/ruleset/country_side.rs` — `RuleSet::prone_speed_for`, which returns
  `None` while Phobos is off and otherwise resolves the type value first and
  then the flag-selected global.
- `rules/object_type.rs` — `ObjectType::prone_speed`, read only for
  `[InfantryTypes]` sections, as `InfantryTypeExt` is.
- `sim/infantry.rs` — `apply_prone_speed` takes the resolved multiplier;
  `None` keeps the retail integer arms byte for byte.
- `sim/movement/walk_step.rs` — applies it where the foot step is paid, and
  `sim/movement/movement_tick.rs` / `sim/movement/parallel_pass.rs` resolve it
  once per prone infantryman from the same `is_prone_for_damage` gate the
  crawls byte uses.

## Compatibility notes

- The multiplier is applied where VERA20K pays a foot step, not inside a single
  native `GetMovementSpeed` port; every consumer that asks for a prone
  infantryman's step speed sees the configured value, but a caller that reads
  the type's speed without walking does not.
- Non-positive speeds return unchanged, keeping the existing retail-arm guard;
  the hook itself would multiply them.
- Speeds are whole leptons, as the native `int` current speed is.
- A game without the switch still reads the two globals into `GeneralRules`; with
  retail data no key is present, so nothing switches Phobos on.
