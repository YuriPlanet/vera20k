---
layout: default
title: "Customize repair buildings"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Customize repair buildings

Phobos lets a BuildingType tune the service of `UnitRepair=`, `UnitReload=`,
`Hospital=` and `Armory=` buildings: how often they service a unit and how
much each paid tick restores and costs.

```ini
[BuildingType]                    ; rulesmd.ini or the map's type data
Units.RepairRate=0.02             ; game minutes, nullable
Units.RepairStep=40               ; Strength per tick, nullable
Units.RepairPercent=2.0           ; cost multiplier, nullable
Units.UseRepairCost=yes           ; false makes the service free, nullable
```

| Key | Default | Effect |
| --- | --- | --- |
| `Units.RepairRate` | stock rate | Service period; `UnitReload` defaults to `[General] ReloadRate`, `UnitRepair` to `URepairRate`, and `Hospital`/`Armory` to `IRepairRate` |
| `Units.RepairStep` | stock step | Strength restored per paid tick; infantry default `IRepairStep`, others `RepairStep` |
| `Units.RepairPercent` | `[General] RepairPercent` | Multiplier in the repair cost |
| `Units.UseRepairCost` | infantry no, others yes | Whether a tick pays |

The readers are `Ext/BuildingType/Body.cpp` (`Units_RepairRate`,
`Units_RepairStep`, `Units_RepairPercent`, `Units_UseRepairCost`); the
values are nullable, so an absent key keeps the stock value. The keys only
exist on a BuildingType; on any other type they read as absent. A
`[General] Phobos=no` master switch keeps the read values inert and stock
data is unchanged.

## Repair rate

`0x44C836` (`Ext/Building/Hooks.cpp`, UnitReload arm) replaces the stock
periodic repair with `rate = max(Units.RepairRate * 900, 1)`: on every
`CurrentFrame % rate == 0` the building sets `SeparateRepair`, walks its
radio links and sends `REPAIR_TICK` to every grounded, damaged link that
answers `NEED_TO_MOVE`, then clears the flag. A negative rate skips the arm;
the stock per-visit tick is still suppressed by the receiver, so the
building repairs nothing while its reloading remains.

VERA implements this in
`sim/docking/airfield_reload.rs::periodic_unit_repairs`, scheduled by
`periodic_repairs_for_dock` from the building's Repair AI each frame. This
keeps the stock `Mission_Repair` return (`ReloadRate * 900`) and its
reload/refuel cadence intact while a shorter custom repair period still
takes effect. The payload flag is `RadioPayload::separate_repair()`.

`0x44B8F1` (Hospital) and `0x44BD38` (UnitRepair) push
`Units.RepairRate.Get(stock)` instead of loading the stock rules field;
VERA uses the same value for the service threshold in
`sim/docking/hospital.rs` and `sim/docking/building_dock.rs`. `0x44BAFA`
(Armory) loads `[General] IRepairRate`; VERA also applies `Units.RepairRate`
there, as the requested behaviour for this port (Phobos itself hooks only
the Hospital arm). Under Ares, `Units.RepairRate` also replaces the
per-docker `ReloadRate` used by `DockReloadTimers`, so the custom service
period applies to each docked aircraft's timer; a negative rate keeps the
per-contact timer and leaves repair disabled by the periodic arm.

## Paid tick

`0x6F4D1A` (`TechnoClass_ReceiveCommand_Repair`) skips the effects of an
ordinary `REPAIR_TICK` when the sender is a `UnitReload` building with
`Units.RepairRate` set and `SeparateRepair` is false. Otherwise it takes
`Units.RepairStep.Get(stock)`, `Units.RepairPercent.Get(RepairPercent)` and
`Units.UseRepairCost.Get(category != Infantry)`, then computes

```
cost = int((Cost / (Strength / (double)step)) * percent)
cost = max(cost, 1)
```

and heals `max(step, 1)`. VERA keeps this in
`sim/radio/receive.rs::unit_repair_terms`; the `SeparateRepair` flag travels
only on the periodic arm's radio payload.

## Residuals

- Phobos' `0x44C836` hook runs only when `Mission_Repair` is dispatched. VERA
  runs the periodic arm from the Repair AI every frame so a rate shorter than
  the stock `ReloadRate` takes effect; the stock visit and reload cadence
  remain `ReloadRate * 900`.
- The Armory rate is the requested VERA extension; Phobos' own hook list does
  not include `0x44BAFA`.
- The periodic arm treats a contact whose health exceeds its Strength like a
  damaged one; native compares `Health < Strength`. Retail health is clamped
  to Strength for units, so no retail scenario reaches it.
- The keys are not authored by retail rules; tests use synthetic rules.
