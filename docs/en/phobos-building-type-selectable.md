# Optional Phobos type select for buildings

This Phobos feature is in every build. With `[General] BuildingTypeSelectable=yes`,
type select picks buildings that the retail ID match refuses, in a game where
Phobos and Ares run ([Ares](ares.md)), as a selected mod that ships `ares.mix`
makes it. VERA reads the key in every build but lets it act only with both
switches on.

```ini
[General]                       ; rulesmd.ini
BuildingTypeSelectable=false    ; boolean, default no
```

With the switch on, a second T press (or the sidebar's TypeSelect button) with
a building selected selects every building of that type the local player owns,
on screen first and across the map when the screen has no more of them.

## Native site

Type select's ID match (`0x00732C30`) admits an object of a listed type when
its CanBeSelectedNow virtual (vt+0x13C) answers true, or, for a building, when
its type has `UndeploysInto=` (`0x00732C61..0x00732C83`). A building's
CanBeSelectedNow (`0x00459C00`) first asks `0x00465D40`, which answers true
only for a 1x1 type with `UndeploysInto=` (Phobos names it
`Is1x1AndUndeployable`), and then the TechnoClass checks at `0x006FC030`. Both
arms need `UndeploysInto=`, so an unmodified game type-selects only buildings
that undeploy, such as a construction yard; a `GAPOWR` is never a seed.

Phobos's `BuildingClass_Is1x1AndUndeployable_BuildingMassSelectable` hook at
`0x00465D40` makes it answer true while the ID match runs and
`[General] BuildingTypeSelectable` is set, so CanBeSelectedNow admits every
building that passes its TechnoClass checks. The hook returns at once when
Ares is not loaded (`AresHelper::CanUseAres`), because both patch the same
region, so VERA gates the switch on Ares and Phobos at run time; the key is a
Phobos key in every build.

The working method in vanilla - hold the second T press and click or band-drag
over the building - never runs the ID match, which is why it already reached
buildings; the tap and the sidebar button both run `UICommands_TypeSelect`,
which is the path the hook patches.

## Where VERA20K owns it

- `rules/ruleset/general.rs` - `GeneralRules::building_type_selectable`, the
  Phobos key and its default.
- `rules/ruleset/country_side.rs` - `RuleSet::building_type_select_admission`,
  the building type admission: RA2's ID-only match or YR's independent
  `UndeploysInto=` arm admits unconditionally; `CanBeSelectedNow`'s type query
  (the Phobos switch, Ares `MassSelectable=`, `ConsideredVehicle=` and
  `PerFactoryQueues=yes`) still requires the instance to pass its TechnoClass
  checks.
- `app/input/entity_pick.rs` - `type_select_candidates` asks the admission for
  a structure and applies `selection_techno_prefix` (the `0x006FC030`
  TechnoClass checks) to the `CanBeSelectedNow` arm. Both callers of the tap
  (the T key and the sidebar's TypeSelect button) and the map-wide stage run
  through it.
