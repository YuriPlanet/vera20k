# Veinholes and weeds

Phobos turns Yuri's Revenge's dormant Tiberian Sun vein code back on. VERA
reads the same keys in every build; with retail data nothing changes.

## Weeder harvesting and storage

- `[VehicleType] Weeder=yes` lets a unit harvest veins like a harvester
  harvests ore: the cell must be `LandType::Weeds` with a `IsVeins=yes` overlay
  whose `OverlayData` is at least `0x30`. A weeder's load rate is
  `HarvesterLoadRate * 3`, and it carries two units per animation cycle
  (`UnitClass::Harvest_Ore_Tick @ 0x0073D450`).
- The scan uses `Search_For_Weed @ 0x004DD150`: the innermost ring, last cell
  wins, instead of the ore scan's first.
- `[BuildingType] Weeder=yes` buildings accept weeders at their dock and pay
  the load into the owner's weed store; the capacity is
  `[General] WeedCapacity=` per House, not per building.
- Weeder vehicles can chrono-move like a chrono miner.

The sidebar total is drawn by the third branch of
`CreditsClass_GraphicLogic_HarvesterCounter @ 0x4A25E0`: the bare number at the
sidebar midpoint `+50` on X and row 2 on Y. It is gated by
`uimd.ini [Sidebar] WeedsCounter.Show=` (default no) and
`[Phobos] ShowWeedsCounter=` (default yes), and positioned by
`[<SIDE>] Sidebar.WeedsCounter.Offset=` / `.Color=`.

## Weed-charged superweapons

`[SuperWeaponType]`:

- `UseWeeds=` (default no) charges the Super from the owner's weed store
  (`SuperClass_AI_UseWeeds`, hook `0x6CBD2C`).
- `UseWeeds.Amount=` (default `[General] WeedCapacity=`) is consumed once per
  charge.
- `UseWeeds.StorageTimer=` (default no) shows the store percentage in the
  sidebar timer.
- `UseWeeds.ReadinessAnimationPercentage=` (default 0.9) drives the
  almost-ready animation stage; below the amount the timer rests at 15 frames
  once the store reaches this fraction, and 915 frames below it.
- `ShowTimer=` is forced off for a weed-charged Super, as Phobos does, so a
  mod's `ShowTimer=yes` cannot make it draw a recharge countdown.

`Type=ChemMissile` no longer exists; a Chem Missile can be rebuilt from an
ordinary Super with these keys.

## Veinholes

The overlay registry already recognises `VEINS`, `VEINHOLE` and
`VEINHOLEDUMMY`, and `[Warhead] Veinhole=`, `[TerrainType] IsVeinhole=` /
`Strength=` and the `VEIN_PROOF` veteran/elite abilities exist. The following
keys are **not ported yet**: `VeinholeGrowthRate`, `VeinholeShrinkRate`,
`MaxVeinholeGrowth`, `VeinDamage`, `VeinholeTypeClass`, `VeinholeWarhead`,
`VeinAttack` and `ImmuneToVeins`. No system grows or shrinks veins, and no vein
cell damages a unit; a mod that sets them gets the stock (inert) behaviour.

