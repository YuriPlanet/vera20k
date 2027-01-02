# Sold EVA cue (`EVA.Sold`) and per-type `SellSound`

Phobos replaces the stock sale lines with the sold type's `EVA.Sold` and the
stock sale sound with its `SellSound`. The Foot arm hooks `FootClass_Sell` at
`0x4D9F7B` (`Ext/Building/Hooks.Selling.cpp:18-21`) for a unit or aircraft
under `IsControlledByCurrentPlayer`; the building arm hooks
`BuildingClass_Mi_Selling_EVASold_UndeploysInto` at `0x449CC1` (`:63-79`)
under `IsOwnedByCurrentPlayer` when `(!ArchiveTarget || !UndeploysInto)`,
replacing the stock `EVA_StructureSold` (this also announces a conyard sold
instead of redeployed). The building stage-1 sound hook
`BuildingClass_Mi_Selling_PlaySellSound` at `0x44A7CF` (`:81-94`) replaces
the stock sell sound with the type's `SellSound`. The upgrade-refund arm's
`BuildingClass_Mi_Selling_EVASold_Plug` hook at `0x44AB22` (`:104-120`)
unconditionally skips stock's `VoxClass::PlayEVA(EVA_StructureSold)` on every
upgrade-pop visit (its replacement cue is compiled out); only the host sale at
`0x449CC1` announces the sale.

```ini
[SOMETECHNO]
EVA.Sold=      ; NullableIdx<VoxClass>, a [DialogList] identity
SellSound=     ; NullableIdx<VocClass>, a [SoundList] sound
```

## Behavior

- **Absent key.** `EVA.Sold` plays the stock line: `EVA_UnitSold` for a sold
  Foot and `EVA_StructureSold` for a sold building. `SellSound` falls back to
  `[AudioVisual] SellSound=`.
- **Named cue.** `EVA.Sold` is resolved against the fixed EVA catalog and
  `SellSound` against the fixed sound catalog (both case-insensitive, storing
  the catalog's spelling). The resolved identity replaces the stock cue.
  `SellSound` plays with `VocClass::PlayAt` at the sold object's location;
  with Phobos off the Foot sale keeps the stock global cue.
- **Unknown name.** A name the catalog does not define is a native parse
  failure and keeps the field's previous state per rules pass: unset when no
  earlier pass set it (stock line/global fallback), or the earlier pass's
  valid state when a later map/mode pass names an unknown cue.
- **Explicit silence.** `none` and `<none>` match native
  `INIClass::IsBlank`, storing `-1` and silencing the cue; a retained present
  empty projection stores `-1` too. A catalog entry literally named `none`
  wins because `FindIndex` runs before `IsBlank`. gamemd's text parser drops
  `Key=`, so a file-authored blank line normally coincides with an absent key
  and keeps the stock cue.
- **Local owner.** The unit line and Foot sale sound are emitted only for the
  owner's human player (`HouseClass::IsHumanPlayer @ 0x0050B6F0` at the sale
  site); the app applies the same local-owner test to the building line and
  the type-authored Foot cue. Another house's sale stays silent.
- **Upgrade-refund visits.** With Phobos active, popping a building upgrade
  for a refund emits neither the stock nor the custom sale EVA line; the final
  host sale still announces once.
- **Phobos switch.** Either key enables Phobos by itself. With
  `[General] Phobos=no` (or the player's Phobos setting off) both fields are
  cleared and the stock cues play.

## Where VERA20K owns it

- `ObjectType::phobos_eva_sold` (`rules::object_type`) stores unset, explicit
  silence, or the authored name. `IniSection::read_string_presence` in
  `rules::ini_value` reads the raw spelling for rules-only projections.
- `EvaRegistry::read_phobos_nullable_reference` in `rules::sound_ini` folds
  every projected rules pass through native `NullableIdx<VoxClass>::Read`
  semantics: catalog lookup first, then `IsBlank` (`none`/`<none>`) as `-1`,
  and an unknown name keeps the previous pass's state.
  `RuleSet::bind_type_eva_references` in `rules::ruleset::loading` binds every
  type's value after the type readers run while Phobos plays.
- `PhobosTechnoExtras::sell_sound` (`rules::phobos_techno_extras`) reads the
  raw `SellSound` spelling; `RuleSet::bind_type_sound_references` resolves it
  against `SoundRegistry` with the same nullable/layered semantics and
  `ObjectType::phobos_sell_sound` exposes it to the sale paths.
- `sim::production::production_sell::foot_on_sold` emits
  `SimSoundEvent::HouseEvaNamed { owner, event }` for a named Foot cue, emits
  nothing for explicit silence, and keeps `SimSoundEvent::HouseEva` with
  `EVA_UnitSold` when unset. Under Phobos it emits `SimSoundEvent::VocAt` at
  the Foot's position with the type `SellSound` or the global fallback (silent
  for explicit `none`); with Phobos off it keeps `SimSoundEvent::WallSold`.
- `sim::production::production_sell::sale_sounds` picks the building type's
  `SellSound` (or the global fallback, silent for explicit `none`) at the
  building's location. `sell_stage_zero` suppresses the upgrade-refund
  `SimSoundEvent::StructureSold` while Phobos plays, and `sell_complete`
  emits `StructureSold` when `!undeploys || (rules.phobos() &&
  entity.archive_target().is_none())`.
- `app::match_runtime::sound_dispatch` resolves the sold building type's
  `EVA.Sold` for `SimSoundEvent::StructureSold`, forwarding the replacement
  cue, skipping both HUD text and voice for explicit silence, or using
  `EVA_StructureSold`; its `HouseEvaNamed` arm forwards the type-authored Foot
  cue for the local owner under the EVA audio gate.
- Digest part `phobos-eva-sold-v1` names `EVA.Sold`, and
  `phobos-sell-sound-v1` (appended to `LATER_PARTS`) names `SellSound`; each
  folds per-type values differing from their unset default when Phobos plays.
- Regression tests: `rules::phobos_eva_sold_tests`,
  `rules::phobos_techno_extras_tests`,
  `sim::production::production_sell::unit_sale_tests`,
  `sim::production::production_sell::considered_vehicle_sale_sound_tests`,
  `sim::production::building_upgrade_sale_tests`, and
  `app::match_runtime::sound_dispatch::tests`.

## Standalone RuleSet builder

- **Direct `RuleSet::from_ini` callers.** A test or tool that builds a
  `RuleSet` directly from an INI without calling the
  `bind_type_audio_references` pass keeps the authored `EVA.Sold` and
  `SellSound` spellings without catalog canonicalization, unknown-name
  rejection, or `none`/catalog precedence. Production loads always run the
  binders, and tests that check those cases call them directly; this is an API
  boundary of the standalone builder, not a gameplay path.
