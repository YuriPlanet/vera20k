---
layout: default
title: "Custom Phobos insignia"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Custom Phobos insignia

This Phobos feature is in every build. It replaces the stock rank block when
Phobos plays, and the rules only take effect through the game's Phobos data
([Phobos](phobos.md#the-phobos-switch)). With Phobos off, Ares insignia
(when Ares plays) or the stock PIPS rank drawing stays in place. Ares's
per-type insignia keys are read in either rules mode, so when Ares plays
from its other keys without `ares.mix`, its rank leaf still draws the
custom SHPs; a game with Ares off keeps the stock rank leaf. Phobos wins
when both extensions are on.

The native identity is Phobos `TechnoExt::DrawInsignia`
(`src/Ext/Techno/Body.Visuals.cpp`) behind
`TechnoClass_DrawExtras_Insignia @ 0x6F534E`, which skips the stock rank leaf
at `0x6F5388` and calls `DrawInsignia` instead. The type catalog is Phobos
`InsigniaTypeClass` (`src/New/Type/InsigniaTypeClass.cpp`).

## Global visibility and placement

```ini
[General]
EnemyInsignia=yes                 ; default yes; shared with Ares
DisguiseBlinkingVisibility=owner  ; default owner; comma-separated AffectedHouse flags

[AudioVisual]
DrawInsignia.OnlyOnSelected=no    ; default no
DrawInsignia.UsePixelSelectionBracketDelta=no ; default no
DrawInsignia.AdjustPos.Infantry=5,2            ; default 5,2
DrawInsignia.AdjustPos.Units=10,6             ; default 10,6
DrawInsignia.AdjustPos.Buildings=10,6         ; default 10,6
DrawInsignia.AdjustPos.BuildingsAnchor=       ; unset: no anchor; top|lefttop|leftbottom|bottom|rightbottom|righttop
```

`EnemyInsignia` is the default for a type's own `Insignia.ShowEnemy`: an
enemy's rank is drawn when the viewer is allied to the owner, is the observer
house, or the effective `ShowEnemy` value is true. A disguised techno follows
the worn type and house while the observer cannot see through the disguise.

`DisguiseBlinkingVisibility` is an `AffectedHouse` audience (`owner`, `allies`,
`enemies`, `neutral`, `team`, `others`, `all`, `none`, or a comma-separated
combination) that sees through a disguised techno's blink. The native call is
`CanTargetHouse(flags, owner, current player)`: the disguised object's real
owner is the source and the current player is the target, not the reverse. An
observer house always sees through. A country/house-type section can override
the global value:

```ini
[Americans]
DisguiseBlinkingVisibility=neutral
```

In that override `none` means no audience, while `<default>` clears it and
invalid text keeps the previous value.

`OnlyOnSelected=yes` hides every insignia except on selected or mouse-hovered
objects. The stock rank block is still skipped when Phobos is on.

The offsets are screen pixels added after the object's rank position. A
building with `BuildingsAnchor=` is placed from the building selection
bracket's anchor point before the building offset is added; without it the
offset is added to the object's own position. `UsePixelSelectionBracketDelta`
adds the type's `PixelSelectionBracketDelta` to the vertical position of every
category.

## Per-TechnoType keys

```ini
[TechnoType]
Insignia=                         ; base SHP for all ranks
Insignia.Rookie=                  ; one rank; overrides the base image
Insignia.Veteran=
Insignia.Elite=
InsigniaFrame=-1                  ; base frame, -1 keeps the default
InsigniaFrame.Rookie=-1
InsigniaFrame.Veteran=-1
InsigniaFrame.Elite=-1
InsigniaFrames=-1,-1,-1           ; shorthand for Rookie,Veteran,Elite; single frames win
Insignia.ShowEnemy=               ; unset retains; none/<none>/<default> inherit EnemyInsignia; yes/no sets it
```

The names are SHP file names without the `.shp` suffix; VERA appends it when
missing. The common `Insignia` and `InsigniaFrame` keys apply to all three
ranks and the rank-specific keys override their own rank. The same shape
history and frame rules apply on every reached Rules pass: later names append
to the retained list, and a file that fails to load leaves the earlier loaded
file in use. `InsigniaFrames` is a three-value shorthand; an explicit
`InsigniaFrame` value other than -1 wins over the corresponding shorthand
value.

`Insignia.ShowEnemy` is shared with Ares. When Phobos draws, it uses Phobos'
`Nullable<bool>` rules: an absent key retains the previous value (initially
there is no override, so `[General] EnemyInsignia` decides); `none`, `<none>`
or `<default>` clears the override; `yes` and `no` set it.
The Ares path keeps Ares' own nullable rules (`none` means false, `<none>` is
rejected) when Phobos is off. The base `Insignia` and `InsigniaFrame` keys are
also read the Ares way when Phobos is off; the Phobos-only keys are
`InsigniaFrames`, `InsigniaType*` and the `DrawInsignia.*` globals.

## Turret and passenger variants

```ini
[TechnoType]
Gunner=yes                        ; the weapon block exists only for gunner types
WeaponCount=2

Insignia.Weapon1=                 ; N is 1-based, as in Phobos
Insignia.Weapon1.Rookie=
Insignia.Weapon1.Veteran=
Insignia.Weapon1.Elite=
InsigniaFrame.Weapon1=-1
InsigniaFrame.Weapon1.Rookie=-1
InsigniaFrame.Weapon1.Veteran=-1
InsigniaFrame.Weapon1.Elite=-1
InsigniaFrames.Weapon1=-1,-1,-1

Insignia.Passengers0=             ; N is the carried count, 0..Passengers
Insignia.Passengers0.Rookie=
Insignia.Passengers0.Veteran=
Insignia.Passengers0.Elite=
InsigniaFrame.Passengers0=-1
InsigniaFrames.Passengers0=-1,-1,-1
```

The turret variant is selected by the object's current weapon number. The
passenger variant is selected by the carried count, or by total cargo size
when `Passengers.BySize=yes` (default yes), clamped to `Passengers=`. A weapon
variant is merged after a passenger variant, so its shape and frame win when
both are set.

Index rules follow the Phobos source: `InsigniaType.WeaponN`,
`Insignia.WeaponN`, `InsigniaFrame.WeaponN` and `InsigniaFrames.WeaponN` use
1-based weapon numbers, while the `PassengersN` family uses the 0-based carried
count. The source builds the weapon keys with `idx + 1`; older prose that
described the type key as 0-based describes the same slot by a different
numbering. The direct keys retain their values across Rules passes; a variant
without its own key inherits the base variant.

## Type catalog and `InsigniaType`

A type catalog is registered in the rules and each entry is a normal section:

```ini
[InsigniaTypes]
0=SOMEINSIGNIATYPE
1=OTHERINSIGNIATYPE

[SOMEINSIGNIATYPE]
Insignia=PIPS
Insignia.Rookie=
Insignia.Veteran=
Insignia.Elite=
InsigniaFrame=-1
InsigniaFrame.Rookie=-1
InsigniaFrame.Veteran=-1
InsigniaFrame.Elite=-1
```

A TechnoType applies the whole entry with `InsigniaType=`, or per variant with
`InsigniaType.WeaponN=` / `InsigniaType.PassengersN=`:

```ini
[TechnoType]
InsigniaType=SOMEINSIGNIATYPE
InsigniaType.Weapon1=SOMEINSIGNIATYPE
InsigniaType.Passengers0=OTHERINSIGNIATYPE
```

An active type supplies the shape and frame for the variant, and its entry has
no frame vector; the variant's direct `Insignia*` keys are stored but ignored
for drawing while the type remains active. An unknown name leaves the active
pointer unchanged. If no type is active, the direct keys draw; if one is
active, an unknown name does not make the direct keys visible. The pointer is
retained across Rules passes: a later layer without the key keeps the earlier
type, and the type's current entry is re-read from the catalog. A blank value,
`none` or `<none>` clears the pointer, after which the stored direct keys draw
again. An entry actually named `none` is resolved first and remains a usable
name. `none`/`<none>` are reachable from a normal INI; a blank reset still
needs a synthetic or in-memory entry because VERA's fresh INI loader drops
empty values.

The type entry reads only `Insignia=` and `InsigniaFrame=` (with their rank
keys); it does not read `InsigniaFrames`, palettes or turret/passenger
variants. `DisguiseBlinkingVisibility` is not a type key; it is a
`[General]` global with a country/house-type override.

## Shape and frame selection

Drawing resolves the base variant, then a passenger variant, then a weapon
variant. Each assignment replaces the previous shape only when its SHP
pointer is non-null; a variant with no shape leaves the previous shape in
use. The selected layer's newest loaded file wins, so a failed later load
falls through to the earlier file rather than to stock art.

Without any custom shape the stock `PIPS.SHP` is used. A custom shape defaults
to frame 0 when no frame is set; a stock PIPS shape uses the stock defaults
(Veteran 14, Elite 15, Rookie none). The final frame is the variant's single
`InsigniaFrame` when it is not -1, else its `InsigniaFrames` entry for the
rank, else the default. The same precedence applies to catalog entries. The
custom/stock choice is made from the resolved shape, so a missing custom file
also falls back to stock frames.

## Test scene

`tests/maps/phobos-custom-insignia.map` is an interactive scene derived from
the placement-preview map. It places three player MTNKs and three player GIs
at Rookie, Veteran and Elite, two player variant transports (`FV` with
`InsigniaType.Weapon1=` and `HTK` with `InsigniaType.Passengers0=`), one
player `GAPOWR`, and two Soviet tanks; see
`tests/maps/phobos-custom-insignia.md` for the unit layout and the expected
result.

## Where VERA20K owns it

- `rules/insignia_type.rs` — the `[InsigniaTypes]` catalog, per-type variant
  accumulation, type resolution and `DrawInsignia.*` globals.
- `rules/ruleset.rs` — the per-country/house-type `DisguiseBlinkingVisibility`
  override; `rules/ruleset/country_side.rs` exposes its query.
- `rules/object_type.rs` — the per-type Phobos insignia block and
  `Passengers.BySize`.
- `rules/native_processing/pass_references.rs` — catalog reads on each Rules
  pass before the type bodies.
- `rules/native_processing/pass_techno.rs` — per-pass insignia reads with the
  same-pass catalog state.
- `app/presentation/ui_overlays.rs` — visibility, type/weapon/passenger
  selection, shape/frame resolution, offsets and the final rank strip.
- `render/selection_overlay.rs` — catalog/type SHP loading and the stock PIPS
  fallback.

## Residuals

- Phobos `InsigniaPalette*` (base, rank, weapon and passenger palettes) is not
  ported. VERA draws the resolved shape through its plain rank strip palette.
- `Passengers.BySize` is read from the type's base rules section; a scenario
  or later-layer override is not projected.
- The passenger variant vector is capped at 1024 entries; Phobos reads one
  entry per `Passengers + 1` without an upper bound.
- The type's `InsigniaType` pointer keeps direct keys stored but ignored while
  the type is active; a blank reset needs an in-memory key because VERA's
  fresh INI parser drops empty values. `none`/`<none>` reset a real INI-loaded
  pointer.
- A country/house-type `DisguiseBlinkingVisibility` override is applied to
  custom insignia's blink gate; the older feature-gated disguise-owner helper
  in `unit_body_draw_tests` is not changed by this feature.
- No native visual comparison anchors the exact screen position, palette or
  SHP frame yet; the test map is an interactive smoke scene, not a pixel
  oracle.
