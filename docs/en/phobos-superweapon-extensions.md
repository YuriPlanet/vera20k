---
layout: default
title: "Phobos superweapon extensions"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos superweapon extensions

Every VERA20K build compiles these features; they are dormant until Phobos plays.
The keys and defaults follow the Phobos superweapon documentation.

## Availability and influence

- `SW.AllowPlayer` / `SW.AllowAI` and `SW.TechLevel` gate whether a house may use the superweapon.
- `SW.Shots` caps the number of successful launches per house (negative is unlimited); availability
  returns false once the house has reached the cap.
- `SW.AuxTechnos` / `SW.NegTechnos` check owned present and limboed technos; LimboDelivery buildings count.
- `SW.Designators`, `SW.Inhibitors`, `SW.AnyDesignator`, `SW.AnyInhibitor` plus TechnoType
  `DesignatorRange` / `InhibitorRange` restrict targeting; the range falls back to `Sight`.
  Dedicated range reads also run without Ares, and shared Ares key names do not select either switch by themselves.

## Limbo delivery, firing effects and linked superweapons

- `LimboDelivery.Types`, `.IDs`, `.RollChances` and `.RandomWeightsN` create tracked virtual buildings
  (build limit, prerequisites, auxiliary providers and fuel/charge recheck are updated). They have no map entity.
  Virtual buildings contribute factory-plant cost factors, ore-purifier bonuses, the spy-satellite provider,
  prerequisites and `BuildLimit=` counts, and in Ares-form games they count for `KeepAlive` end-of-game survival
  and Ares trigger events.
- `LimboKill.AffectsHouse`, `.IDs`, `.Counts` remove tracked virtual buildings. The older
  `LimboKill.Affected` is a compatibility alias for `LimboKill.AffectsHouse`; the latter wins when both exist.
- `SW.Next` with `.RealLaunch`, `.IgnoreInhibitors`, `.IgnoreDesignators`, `.RollChances` and
  `.RandomWeightsN` fires chained superweapons on the same target cell.
- `SW.Link` with `.Grant`, `.Ready`, `.Reset`, `.RollChances` and `.RandomWeightsN` links another
  superweapon; `SW.InitialReady` is honoured for newly granted one-time superweapons.
- `Message.LinkedSWAcquired` / `EVA.LinkedSWAcquired` notify the firing house.

## On-target weapons and conversion

- `Detonate.Weapon`, `Detonate.Warhead`, `Detonate.Damage`, `Detonate.AtFirer` and
  `Detonate.Warhead.Full` use the full weapon/warhead detonation path at the impact point:
  `Detonate.Weapon` goes through weapon detonation (including projectile/weapon presentation and warhead
  effects), and `Detonate.AtFirer` prefers the firing building's coordinates. With no firing building it
  detonates at `(0,0)`, matching current Phobos source's `CoordStruct::Empty`; the older Chinese
  documentation saying "no release without a firer" disagrees with that source. An unknown
  `Detonate.Weapon` resolves to null and falls through to `Detonate.Warhead` (`Detonate.Warhead.Full`
  selects the full warhead detonation or `DamageArea`).
- `ConvertN.From`, `ConvertN.To`, `ConvertN.AffectsHouse` and `Convert.ResetValues` convert infantry,
  vehicles and aircraft. The default house mask is `owner` (the Chinese doc's `team` is a stale translation;
  current Phobos source and English docs both use `owner`). Cargo inside transports and building occupants
  (the `FootClass` units inside `InfantryAbsorb`/`UnitAbsorb` containers) are converted too, refreshing
  their stored cargo sizes and transport hold state; buildings themselves are not converted.
  `Convert.AffectedHouses` is the deprecated alias and `Convert.AffectsHouse` overrides it when present.

## Other keys

- `[General] AISuperWeaponDelay` overrides the AI superweapon check delay per house timer;
  values <= 0 check every frame.
- `TabIndex` places the superweapon cameo on the building, defense, infantry or vehicle sidebar tab.
- `EMPulse.WeaponIndex` selects the firing weapon slot for EMP cannon buildings; a negative value runs
  `SelectWeapon` against the EMP target to choose the slot. `EMPulse.SuspendOthers` suspends other EMP
  superweapons until the shot finishes; if the firing building dies or stops firing first, the next house
  superweapon update clears the suspended entries and restores them.
- `Message.Activated.Owner/Allies/Enemies` and `EVA.Activated.Owner/Allies/Enemies` send
  side-specific text and EVA to the firing house, its allies and its enemies. Successfully launched engine-route
  superweapons also raise Ares trigger events 77 (Launch) and 75 (Activated).
- The new house state, virtual-building and superweapon shot-count fields are registered in the snapshot
  layout migration history (`8C9A1BA7`), so older saves migrate normally.

## Known boundaries

- Virtual LimboDelivery buildings still do not reproduce every upstream LimboCreate side effect:
  `ConYards`/`SecretLabs` lists, `PowerPlantEnhancer`, virtual-object `AutoDeath`, `RecheckPower` and
  discovery side effects are not modelled. The documented providers (cost factors, purifier, spy satellite,
  KeepAlive, prerequisites/build limit and superweapon availability) are implemented.
- `KeepAlive` follows Phobos' hook into Ares' survival check and counts only in Ares-form games with Phobos enabled.
