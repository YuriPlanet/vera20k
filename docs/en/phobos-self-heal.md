---
layout: default
title: "Phobos building-provided self-heal"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos building-provided self-heal

This feature is in every build. A game plays it when its rules, mode or map
hold one of these keys, or when `[General] Phobos=yes` turns Phobos on; with
Phobos off the stock hospital and machine-shop counters heal exactly as
gamemd does. The keys cap and share those counters, choose which arm a
TechnoType receives, and choose the pips drawn for it.

```ini
[General]                                  ; rulesmd.ini
InfantryGainSelfHealCap=                   ; integer, unset means no cap
UnitsGainSelfHealCap=                      ; integer, unset means no cap
GainSelfHealAllowMultiplayPassive=true     ; boolean, default true
GainSelfHealFromPlayerControl=false        ; boolean, default false
GainSelfHealFromAllies=false               ; boolean, default false

[AudioVisual]                              ; rulesmd.ini
Pips.SelfHeal.Infantry=13,20               ; PIPS.SHP frames, infantry/unit arms
Pips.SelfHeal.Units=13,20                  ; PIPS.SHP frames, infantry/unit arms
Pips.SelfHeal.Buildings=13,20              ; PIPS.SHP frames, infantry/unit arms
Pips.SelfHeal.Infantry.Offset=25,-35       ; pixels, default 25,-35
Pips.SelfHeal.Units.Offset=33,-32          ; pixels, default 33,-32
Pips.SelfHeal.Buildings.Offset=15,10       ; pixels, default 15,10

[SOMETECHNO]                               ; a TechnoType
SelfHealGainType=                          ; noheal|infantry|units, nullable
```

The caps are nullable: absent leaves the original unbounded sum, while a set
value is used as `max(value, 1)`, so `0` and negative values still allow one
step. A cap is tested after every contributing building is added, matching
Phobos' early exit; it does not change which buildings are registered, only
how much the beneficiary receives.

## Counts and sharing

The stock counters are `HouseClass+0x164` (`InfantryGainSelfHeal`) and
`+0x168` (`UnitsGainSelfHeal`). A building adds its own integer key value when
placed, so two hospitals with `InfantryGainSelfHeal=2` contribute four, not
two. Phobos sums the beneficiary house's counter and, when a sharing switch
admits it, other houses' counters. Houses are visited in native registration
order.

- `GainSelfHealAllowMultiplayPassive` gates the **beneficiary** house. When
  false, a `MultiplayPassive=yes` owner neither heals nor draws a pip. A
  passive house can still contribute a building to a non-passive owner when a
  sharing switch admits it.
- `GainSelfHealFromPlayerControl` is campaign-only. It admits buildings owned
  by every house with `PlayerControl=yes` or `IsHumanPlayer`, sharing them
  among those houses.
- `GainSelfHealFromAllies` admits an allied contributor. The test is
  `contributor.IsAlliedWith(owner)`, not the reverse. In campaign, houses with
  `PlayerControl=yes` or `IsHumanPlayer` are excluded from this arm, so the
  player-control switch owns them; multiplayer does not exclude them.

The two switches are independent. With both on, a campaign player-controlled
house shares through the first and an allied non-player house through the
second; a house admitted by both is counted once.

## `SelfHealGainType`

An unset key keeps the original class default:

| Type | Arm |
| --- | --- |
| Infantry | `infantry` |
| Vehicle with `Organic=yes` | `infantry` |
| Other Vehicle | `units` |
| Aircraft | none |
| Building | none |

An explicit value wins over the default: `infantry` and `units` select that
house counter, and `noheal` refuses both. An explicit arm reaches a class
whose default is none, including an Aircraft or Building. Like Phobos'
`Nullable`, `<default>`, `none` and `<none>` clear the override; an empty value
keeps the current one because Phobos' INI reader never sees it.

The periodic pulse still uses stock `SelfHealInfantryFrames` /
`SelfHealUnitFrames` and `SelfHealInfantryAmount` / `SelfHealUnitAmount`,
multiplied by the counted contributors and clamped to the missing health.
Phobos' hook (`TechnoClass_AI_SelfHealGain`, `0x6FA793`, skipping stock to
`0x6FA941`) replaces both stock arms with that one pulse; VERA does the same
when `RuleSet::phobos()` is on.

## Pips

The self-heal pip is drawn when the owner or any admitted contributing house
has a **positive** counter (Phobos' `hasSelfHeal`), not when the signed sum is
greater than zero. A negative contributor therefore cannot hide a positive
owner or ally. The pip test does **not** apply the cap: a capped beneficiary
with one contributing building still shows the pip. It also applies the
passive gate first.

`Pips.SelfHeal.Infantry`, `.Units` and `.Buildings` each hold a frame pair:
X is the infantry arm and Y the vehicle arm. `Pips.SelfHeal.*.Offset` is the
base pixel offset. Infantry uses the Infantry pair and offset; Unit and
Aircraft use the Units pair and offset (an Aircraft explicitly set to
`infantry` uses the Units pair's X frame with the Units offset). A moving unit
adds its `PixelSelectionBracketDelta` to the Y offset, as the health bar does.

A building uses the Buildings pair and offset with Phobos' foundation/height
term:

```text
x = offset.X + 60/2 * foundationHeight
y = offset.Y - 30/2 * foundationHeight - ArtHeight * 30/2
```

relative to the projected foundation edge, where `foundationHeight` is the
foundation's cell height and `ArtHeight` is the effective Art `Height=`. A
damaged beneficiary darkens the pip for frames 0 through 5 of its arm's
period (`CurrentFrame % period <= 5`), using ordinary draw state otherwise.

## Native sites

- `Ext/Techno/Body.Update.cpp`, `TechnoExt::ApplyGainedSelfHeal`, is the
  healing body: arm selection, cap, contributor walk, the health clamp and the
  `ToggleDamagedAnims(false)` tail (`BuildingClass::ToggleDamagedAnims`,
  `0x00451EE0`).
- `Ext/Techno/Body.Visuals.cpp`, `TechnoExt::DrawSelfHealPips`, selects the
  frame pair, offsets and destination-halving selector.
- `Ext/Techno/Hooks.cpp:146` hooks `0x6FA793` and resumes at `0x6FA941`,
  replacing both stock `TechnoClass::AI_Update` arms.
- `Misc/Hooks.BugFixes.cpp:500` hooks `0x6FA781`, the stock `SelfHealing=yes`
  per-object tail, and calls `Mark(Change)` and `ToggleDamagedAnims(false)` on
  a building that reaches it, without a pre-heal damage gate.
- `Ext/Techno/Hooks.Pips.cpp`, `TechnoClass_DrawPips_SelfHealGain`, hooks
  `0x70A4FB` and resumes at `0x70A6C0`, drawing the pip before the stock pips.
- `Ext/Rules/Body.cpp` and `Ext/Rules/Body.h` read the `[General]` and
  `[AudioVisual]` keys and their defaults.
- `Ext/TechnoType/Body.cpp` reads `SelfHealGainType`; `Utilities/TemplateDef.h`
  implements its `Nullable` and `noheal|infantry|units` parsing.

## Where VERA20K owns it

- `rules/ruleset/general.rs` — the five `[General]` values, six pip values and
  their defaults and Phobos reads.
- `rules/object_type.rs` and `rules/object_type/reader.rs` — the
  `SelfHealGainType` enum, its nullable parser and the retained type field.
- `rules/object_type/queries.rs` — `self_heal_gain_type()`, which resolves the
  explicit value or the class/organic default.
- `sim/self_heal.rs` — `gain_arm`, the shared contributor walk, the
  per-house positive pip test, the passive gate, campaign/ally sharing and
  the cap.
- `sim/world/techno_ai/common_body.rs` — the Phobos pulse, the stock two-arm
  fallback and both building-art return paths.
- `sim/particles/spawn.rs` — `self_heal_tail_applies`, shared by the smoke
  retirement and the building art tail.
- `sim/building_art.rs` — `set_building_damage_state(..., false, ...)`, the
  explicit `0x00451EE0` arm.
- `app/presentation/ui_overlays.rs` — the Phobos pip frame, offset, blinking
  selector and the building foundation/height position.
- `rules/ruleset/config_hash.rs` — the caps, sharing switches and per-type
  `SelfHealGainType` in the Phobos rules digest.

## Building art tail

The healing tail retires the damage smoke through VERA's existing owner. Two
Phobos building-art tails share that health/height gate:

- `TechnoExt::ApplyGainedSelfHeal` only toggles a building that was damaged
  before the pulse and now has `Health% > ConditionYellow` or
  `GetHeight() < -10`.
- The `0x6FA781` bugfix hook toggles any stock `SelfHealing=yes` building that
  reaches the stock per-object tail; it has no pre-heal damage gate, matching
  the hook.

VERA calls `set_building_damage_state(..., false, ...)` on the `0x00451EE0`
owner after either pulse, so an occupied damage arm is replaced even when the
height arm keeps the health reading damaged. The renderer reads `building_art` every
frame, so the native `Mark(Change)` needs no separate VERA operation. The
earlier `ApplyGainedSelfHeal` residual is closed, and the stock
`SelfHealing=yes` path is covered too.
