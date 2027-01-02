# Sold EVA cue (`EVA.Sold`)

Phobos replaces the stock sale lines with the sold type's `EVA.Sold`. The
Foot arm hooks `FootClass_Sell` at `0x4D9F7B`
(`Ext/Building/Hooks.Selling.cpp:18-21`) for a unit or aircraft under
`IsControlledByCurrentPlayer`; the building arm hooks
`BuildingClass_Mi_Selling_EVASold_UndeploysInto` at `0x449CC1`
(`:73-79`) for a building that is not undeploying under
`IsOwnedByCurrentPlayer`, replacing the stock `EVA_StructureSold`.

```ini
[SOMETECHNO]
EVA.Sold=      ; NullableIdx<VoxClass>, a [DialogList] identity
```

## Behavior

- **Absent key.** The stock line plays: `EVA_UnitSold` for a sold Foot and
  `EVA_StructureSold` for a sold building.
- **Named cue.** The name is resolved against the fixed EVA catalog
  (case-insensitive, storing the catalog's spelling). The resolved
  `[DialogList]` identity replaces the stock line.
- **Unknown name.** A name the catalog does not define leaves the field unset,
  so the stock line plays.
- **Explicit silence.** A retained present empty value stores native `-1` and
  silences the line. gamemd's text parser drops `Key=`, so a file-authored
  blank line normally coincides with an absent key and keeps the stock line;
  the explicit-silence arm serves retained projections that keep empty values.
- **Local owner.** The unit line is emitted only for the owner's human player
  (`HouseClass::IsHumanPlayer @ 0x0050B6F0` at the sale site); the app applies
  the same local-owner test to the building line and the type-authored Foot
  cue. Another house's sale stays silent.
- **Phobos switch.** The key enables Phobos by itself. With
  `[General] Phobos=no` (or the player's Phobos setting off) the field is
  cleared and the stock lines play.

## Where VERA20K owns it

- `ObjectType::phobos_eva_sold` (`rules::object_type`) stores unset, explicit
  silence, or the authored name. `IniSection::read_string_presence` in
  `rules::ini_value` reads presence without turning a blank into absence when
  a retained projection preserves it.
- `EvaRegistry::read_phobos_nullable_reference` in `rules::sound_ini` resolves
  a present value against `[DialogList]`; `RuleSet::bind_type_eva_references`
  in `rules::ruleset::loading` binds every type's value after the type readers
  run while Phobos plays.
- `sim::production::production_sell::foot_on_sold` emits
  `SimSoundEvent::HouseEvaNamed { owner, event }` for a named Foot cue, emits
  nothing for explicit silence, and keeps `SimSoundEvent::HouseEva` with
  `EVA_UnitSold` when unset.
- `app::match_runtime::sound_dispatch` resolves the sold building type's
  `EVA.Sold` for `SimSoundEvent::StructureSold`, forwarding the replacement
  cue, skipping both HUD text and voice for explicit silence, or using
  `EVA_StructureSold`; its `HouseEvaNamed` arm forwards the type-authored Foot
  cue for the local owner under the EVA audio gate.
- Digest part `phobos-eva-sold-v1` names `EVA.Sold` and folds per-type values
  differing from their unset default when Phobos plays.
- Regression tests: `rules::phobos_eva_sold_tests`,
  `sim::production::production_sell::unit_sale_tests`, and
  `app::match_runtime::sound_dispatch::tests`.

## Standalone RuleSet builder

- **Direct `RuleSet::from_ini` callers.** A test or tool that builds a
  `RuleSet` directly from an INI without calling the
  `bind_type_audio_references` pass keeps the authored `EVA.Sold` name without
  catalog canonicalization or unknown-name rejection. Production loads always
  run the binder, and tests that check unknown names call it directly; this is
  an API boundary of the standalone builder, not a gameplay path.
