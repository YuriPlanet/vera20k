---
layout: default
title: "Controlled MCV deploy and radial indicator visibility"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Controlled MCV deploy and radial indicator visibility

Two independent Phobos globals: one lets a captured MCV deploy, the other
chooses which houses see a building's weapon-range ring.

## Controlled MCV deploy

```ini
[General]
AllowDeployControlledMCV=false       ; boolean, default false
```

With `true`, a mind-controlled MCV may deploy into its Construction Yard, and a
mind-controlled yard may repack into its MCV. The replacement object keeps the
controller, the controller's capture node and the capture ring. Its owner stays
the controller's house; releasing control returns it to the original owner.

The stock gates are `UnitClass::CanDeploySlashUnload @ 0x00700ED0`,
`BuildingClass::CanUndeployMCV @ 0x00449C15`, `BuildingClass::IsControllable @
0x0044F614`, `BuildingClass::CellClickedAction @ 0x00443770` and
`BuildingClass::SetRallyPoint @ 0x00443AB0`. Phobos hooks `0x00700ED0`,
`0x0044F614`, `0x00443770` and `0x00443AB0` at
`Ext/Unit/Hooks.DeploysInto.cpp:9..16`; its deploy transaction transfers the
link at hooks `0x00739956` and `0x0044A03C`. VERA20K implements the admission
and the transfer directly instead of patching the original instructions.

The control transfer runs in both directions:

- MCV to yard: the new building receives the link before the MCV is uninitialised.
- Yard to MCV: the new vehicle receives the link before the yard is uninitialised.

A mind-controlled building still counts as controlled for every other purpose;
only deploy and repack admission changes.

> A neutral MCV that deploys into a Construction Yard still reaches the original
> ownership paths that expect a playable house. Give the mod's power plant,
> refinery and war factory a neutral `Owner=` before allowing such a deploy;
> VERA20K does not add a replacement crash guard for that stock configuration.

## Radial indicator visibility

```ini
[AudioVisual]
RadialIndicatorVisibility=allies     ; owner/self, allies/ally, enemies/enemy, all
```

The key defaults to `allies`. It controls the weapon-range ring a building draws
when selected or when a placement preview highlights its range.

- The current player's own building always draws its ring, whatever the value.
- Another house's ring is visible only when the configured bucket contains that
  house's relation: `allies`, `enemies`, or both (`all`).
- `owner`/`self` limits the ring to its owner. With Phobos off, stock
  `0x00456776` calls `HouseClass::IsHumanPlayer`, so every human house still
  draws its own ring in multiplayer.
- A viewer with no current house is the observer and sees every ring, matching
  Phobos' `IsCurrentPlayerObserver` branch.

Phobos' `BuildingClass_DrawRadialIndicator_Visibility` hook is
`Misc/Hooks.UI.cpp` at `0x00456776`. It keeps the owner's own ring and tests
the viewer's relation with the building owner. VERA20K owns the query in
`app/presentation/radial_indicators.rs`; the rule is read by
`rules/ruleset/general.rs`. The non-building Ares rings keep their existing
owner-only gate and are not part of this key.

`neutral` is accepted by the shared `AffectedHouse` reader, but this hook has
only the ally/enemy split; a neutral relation is treated as `enemies`, matching
Phobos' two-way `IsAlliedWith` test.

## Multiplayer

`AllowDeployControlledMCV` changes which orders a match admits, so an enabled key
enters the simulation configuration digest while Phobos is on. The radial
visibility is presentation-only and does not enter the digest.

## Where VERA20K owns it

- `rules/ruleset/general.rs`: both fields and their Phobos readers; defaults are
  `false` and `allies`.
- `sim/deploy.rs`: `CanDeploySlashUnload` admission.
- `sim/world/world_spawn.rs`: yard repack admission and both conversion paths.
- `sim/capture_manager.rs`: `transfer_mind_control_on_deploy`, which retargets
  the controller node and moves the ring to the replacement object.
- `app/presentation/radial_indicators.rs`: the viewer/owner relation query.

## Residuals

- The capture ring follows the replacement object with the building/unit z
  adjustment. A newly captured object would also restart its attack-line timer;
  the deploy transfer keeps the existing node timer because it is one continuous
  control, not a fresh capture.
- Neutral MCV deployment remains unsafe as described above; it is a stock data
  setup problem, not a supported VERA20K path.